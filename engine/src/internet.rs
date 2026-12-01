//! Invitation-addressed Internet transport. The host owns the endpoint key.
//! n0 handles address discovery, direct UDP path upgrades, and encrypted relay
//! fallback. EasyTier authenticates membership on the inner stream before it
//! admits the peer. Only explicitly assisted networks start this transport.
use easytier::{
    peers::{PeerPacketFilter, peer_manager::PeerManager},
    proto::common::TunnelInfo,
    tunnel::{
        Tunnel,
        common::{FramedReader, FramedWriter, TunnelWrapper},
        packet_def::{PacketType, ZCPacket},
    },
};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, SecretKey,
    endpoint::{Builder, Connection, QuicTransportConfig, RecvStream, SendStream, presets},
};
use quicklan_core::{
    adapter::PeerPath,
    error::{Error, Result},
};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    task::{JoinHandle, JoinSet},
    time::{sleep, timeout},
};

const ALPN: &[u8] = b"quicklan/easytier/1";
const MAX_LINKS: usize = 64;
const HANDSHAKE: Duration = Duration::from_secs(15);
// Same maximum frame as the pinned EasyTier TCP tunnel.
const FRAME_LIMIT: usize = 2000;
type Connections = Arc<Mutex<HashMap<String, Connection>>>;

// The overlay interface is visible to OS address enumeration. A QUIC probe
// addressed to that interface could otherwise validate a route through itself.
// At this boundary EasyTier has already checked the local IPv4 destination.
struct UnderlaySocketFilter(Endpoint);

fn udp_destination(ip: &[u8]) -> Option<u16> {
    if ip.len() < 20 || ip[0] >> 4 != 4 || ip[9] != 17 {
        return None;
    }
    let offset = usize::from(ip[0] & 15) * 4;
    let fragment_offset = u16::from_be_bytes([ip[6], ip[7]]) & 0x1fff;
    if offset < 20 || ip.len() < offset + 8 || fragment_offset != 0 {
        return None;
    }
    Some(u16::from_be_bytes([ip[offset + 2], ip[offset + 3]]))
}

#[async_trait::async_trait]
impl PeerPacketFilter for UnderlaySocketFilter {
    async fn try_process_packet_from_peer(&self, packet: ZCPacket) -> Option<ZCPacket> {
        if packet
            .peer_manager_header()
            .is_some_and(|h| h.packet_type == PacketType::Data as u8)
        {
            if let Some(port) = udp_destination(packet.payload()) {
                // The current bound port can change when the physical network changes.
                if self
                    .0
                    .bound_sockets()
                    .iter()
                    .any(|s| s.is_ipv4() && s.port() == port)
                {
                    return None;
                }
            }
        }
        Some(packet)
    }
}

pub struct MeshTransport {
    task: JoinHandle<()>,
    links: Connections,
    endpoint: Endpoint,
}

impl MeshTransport {
    pub async fn start(
        host_key: Option<&[u8; 32]>,
        host_id: &str,
        manager: Arc<PeerManager>,
    ) -> Result<Self> {
        let host: EndpointId = host_id.parse().map_err(|_| Error::InvalidEndpoint)?;
        if host.to_string() != host_id {
            return Err(Error::InvalidEndpoint);
        }
        Self::bind(
            host_key,
            host.into(),
            manager,
            Endpoint::builder(presets::N0),
        )
        .await
    }

    pub(super) async fn bind(
        host_key: Option<&[u8; 32]>,
        host: EndpointAddr,
        manager: Arc<PeerManager>,
        mut builder: Builder,
    ) -> Result<Self> {
        if let Some(bytes) = host_key {
            let key = SecretKey::from_bytes(bytes);
            if key.public() != host.id {
                return Err(Error::Unauthorized);
            }
            builder = builder.secret_key(key).alpns(vec![ALPN.to_vec()]);
        }
        let streams = QuicTransportConfig::builder()
            .max_concurrent_bidi_streams(u8::from(host_key.is_some()).into())
            .max_concurrent_uni_streams(0u8.into())
            .build();
        let endpoint = timeout(HANDSHAKE, builder.transport_config(streams).bind())
            .await
            .map_err(|_| Error::CoreFailed)?
            .map_err(|_| Error::CoreFailed)?;
        manager
            .add_packet_process_pipeline(Box::new(Arc::new(UnderlaySocketFilter(endpoint.clone()))))
            .await;
        let links = Connections::default();
        let ep = endpoint.clone();
        let live = links.clone();
        let task = if host_key.is_some() {
            tokio::spawn(serve(ep, manager, live))
        } else {
            tokio::spawn(dial(ep, host, manager, live))
        };
        Ok(Self {
            endpoint,
            links,
            task,
        })
    }

    /// Resolve the actual selected QUIC path for EasyTier tunnel_info.remote_addr.
    pub fn path(&self, remote_url: &str) -> Option<PeerPath> {
        let links = self.links.lock().ok()?;
        let connection = links.get(remote_url.strip_prefix("iroh:")?)?;
        let paths = connection.paths();
        let path = paths.iter().find(|p| p.is_selected())?;
        Some(if path.is_relay() {
            PeerPath::Relayed
        } else if path.is_ip() {
            PeerPath::Direct
        } else {
            PeerPath::Unknown
        })
    }
}

impl Drop for MeshTransport {
    fn drop(&mut self) {
        // JoinSet drops abort the host's outstanding handshakes. Closing the
        // endpoint also revokes streams already handed to EasyTier.
        self.task.abort();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let ep = self.endpoint.clone();
            handle.spawn(async move {
                ep.close().await;
            });
        }
    }
}

async fn serve(ep: Endpoint, manager: Arc<PeerManager>, links: Connections) {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            _ = clients.join_next(), if !clients.is_empty() => (),
            incoming = ep.accept() => {
                let Some(incoming) = incoming else {break};
                if clients.len() >= MAX_LINKS {incoming.refuse(); continue;}
                let local_id = ep.id();
                let manager = manager.clone();
                let links = links.clone();
                clients.spawn(async move {
                    let Ok(Ok(conn)) = timeout(HANDSHAKE, async {incoming.await}).await else {return};
                    let handshake = async {
                        let streams = conn.accept_bi().await.ok()?;
                        let stopped = streams.0.stopped();
                        let tunnel = stream_tunnel(local_id, conn.remote_id(), streams);
                        manager.add_tunnel_as_server(tunnel, true).await.ok()?;
                        Some(stopped)
                    };
                    if let Ok(Some(stopped)) = timeout(HANDSHAKE, handshake).await {
                        track(&conn, &links, stopped).await;
                    }
                    conn.close(0u8.into(), b"closed");
                });
            }
        }
    }
}

async fn dial(ep: Endpoint, host: EndpointAddr, manager: Arc<PeerManager>, links: Connections) {
    let mut retry = Duration::from_secs(1);
    loop {
        if let Ok(Ok(conn)) = timeout(Duration::from_secs(30), ep.connect(host.clone(), ALPN)).await
        {
            let handshake = async {
                let streams = conn.open_bi().await.ok()?;
                let stopped = streams.0.stopped();
                let tunnel = stream_tunnel(ep.id(), host.id, streams);
                manager.add_client_tunnel(tunnel, true).await.ok()?;
                Some(stopped)
            };
            if let Ok(Some(stopped)) = timeout(HANDSHAKE, handshake).await {
                retry = Duration::from_secs(1);
                track(&conn, &links, stopped).await;
            }
            conn.close(0u8.into(), b"closed");
        }
        sleep(retry).await;
        retry = (2 * retry).min(Duration::from_secs(15));
    }
}

async fn track(conn: &Connection, links: &Connections, stopped: impl std::future::Future) {
    let id = conn.remote_id().to_string();
    if let Ok(mut links) = links.lock() {
        links.insert(id.clone(), conn.clone());
    }
    tokio::select! {
        _ = conn.closed() => (),
        _ = stopped => (),
    }
    if let Ok(mut links) = links.lock() {
        // A reconnect can replace the old connection before its close arrives.
        if links
            .get(&id)
            .is_some_and(|c| c.stable_id() == conn.stable_id())
        {
            links.remove(&id);
        }
    }
}

fn stream_tunnel(
    local: EndpointId,
    remote: EndpointId,
    (send, recv): (SendStream, RecvStream),
) -> Box<dyn Tunnel> {
    // Opaque URLs carry endpoint IDs only. No fictitious IP/loopback address
    // should appear as a direct path, or trigger a DNS query for an ID.
    let info = TunnelInfo {
        tunnel_type: "iroh".into(),
        local_addr: format!("iroh:{local}").parse().ok(),
        remote_addr: format!("iroh:{remote}").parse().ok(),
        resolved_remote_addr: None,
    };
    Box::new(TunnelWrapper::new(
        FramedReader::new(recv, FRAME_LIMIT),
        FramedWriter::new(send),
        Some(info),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn overlay_drops_probes_to_the_owned_udp_socket_and_passes_application_traffic() {
        let endpoint = Endpoint::builder(presets::Minimal)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        let port = endpoint.bound_sockets()[0].port();
        let filter = UnderlaySocketFilter(endpoint.clone());
        let incoming = |port: u16| {
            let mut ip = [0; 28];
            ip[0] = 0x45;
            ip[9] = 17;
            ip[22..24].copy_from_slice(&port.to_be_bytes());
            let mut packet = ZCPacket::new_with_payload(&ip);
            packet.fill_peer_manager_hdr(1, 2, PacketType::Data as u8);
            packet
        };
        assert!(
            filter
                .try_process_packet_from_peer(incoming(port))
                .await
                .is_none()
        );
        assert!(
            filter
                .try_process_packet_from_peer(incoming(port ^ 1))
                .await
                .is_some()
        );
        endpoint.close().await;
    }

    #[test]
    fn reads_udp_port_only_from_first_ipv4_fragment_including_options() {
        let mut packet = [0; 32];
        packet[0] = 0x46;
        packet[9] = 17;
        packet[26..28].copy_from_slice(&49321u16.to_be_bytes());
        assert_eq!(udp_destination(&packet), Some(49321));
        packet[7] = 1;
        assert_eq!(udp_destination(&packet), None);
        packet[7] = 0;
        packet[9] = 6;
        assert_eq!(udp_destination(&packet), None);
        packet[9] = 17;
        assert_eq!(udp_destination(&packet[..28]), None);
    }
}
