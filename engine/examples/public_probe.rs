//! Explicit, bounded, unprivileged compatibility check. No adapters or system routes.
#[path = "../src/internet.rs"]
mod internet;
use easytier::{
    common::{
        config::{ConfigLoader, TomlConfigLoader, process_secure_mode_cfg},
        stun::StunInfoCollector,
    },
    instance::instance::Instance,
    proto::common::SecureModeConfig,
};
use easytier::{
    peers::PeerPacketFilter,
    tunnel::packet_def::{PacketType, ZCPacket},
};
use quicklan_core::invitation::{Invitation, MAX_TOKEN_BYTES};
use quicklan_core::{
    adapter::candidate_config,
    model::{Bootstrap, Network, Policy, Secret, random_hex},
};
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, UdpSocket},
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use zeroize::Zeroizing;

const COUNT: u16 = 25;
const LABEL: &str = "QuickLAN compatibility test";
const SUBNET: &str = "10.253.249.0/24";
type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

struct Capture(tokio::sync::mpsc::Sender<Vec<u8>>);
impl PeerPacketFilter for Capture {
    fn try_process_packet_from_peer<'a, 'f>(
        &'a self,
        packet: ZCPacket,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Option<ZCPacket>> + Send + 'f>>
    where
        'a: 'f,
        Self: 'f,
    {
        Box::pin(async move {
            if packet
                .peer_manager_header()
                .is_some_and(|h| h.packet_type == PacketType::Data as u8)
            {
                let _ = self.0.send(packet.payload().to_vec()).await;
                None
            } else {
                Some(packet)
            }
        })
    }
}
fn packet(source: u8, destination: u8, sequence: u16) -> Vec<u8> {
    let mut data = vec![0u8; 44];
    data[0] = 0x45;
    data[2..4].copy_from_slice(&44u16.to_be_bytes());
    data[8] = 64;
    data[9] = 17;
    data[12..16].copy_from_slice(&[10, 253, 249, source]);
    data[16..20].copy_from_slice(&[10, 253, 249, destination]);
    data[20..22].copy_from_slice(&41000u16.to_be_bytes());
    data[22..24].copy_from_slice(&41000u16.to_be_bytes());
    data[24..26].copy_from_slice(&24u16.to_be_bytes());
    data[28..].copy_from_slice(b"QuickLAN probe!!");
    data[42..44].copy_from_slice(&sequence.to_be_bytes());
    let mut sum: u32 = data[..20]
        .chunks_exact(2)
        .map(|p| u16::from_be_bytes([p[0], p[1]]) as u32)
        .sum();
    while sum > 65535 {
        sum = (sum & 65535) + (sum >> 16);
    }
    data[10..12].copy_from_slice(&(!(sum as u16)).to_be_bytes());
    data
}

async fn local_relay() -> (Instance, String) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("tcp://{}", listener.local_addr().unwrap());
    drop(listener);
    let cfg = TomlConfigLoader::new_from_str(&format!(
        r#"
listeners = ["{endpoint}"]
stun_servers = []
stun_servers_v6 = []
[network_identity]
network_name = "quicklan-probe-nonmember-relay"
network_secret = "independent-lab-relay"
[flags]
no_tun = true
enable_ipv6 = false
disable_upnp = true
disable_p2p = true
disable_tcp_hole_punching = true
disable_udp_hole_punching = true
relay_network_whitelist = "*"
"#
    ))
    .unwrap();
    cfg.set_secure_mode(Some(
        process_secure_mode_cfg(SecureModeConfig {
            enabled: true,
            local_private_key: None,
            local_public_key: None,
        })
        .unwrap(),
    ));
    let mut instance = Instance::new(cfg);
    instance
        .get_global_ctx()
        .replace_stun_info_collector(Box::new(StunInfoCollector::new(vec![], vec![], vec![])));
    instance.run().await.unwrap();

    (instance, endpoint)
}

struct Peer {
    instance: Instance,
    packets: mpsc::Receiver<Vec<u8>>,
    transport: Option<internet::MeshTransport>,
}

#[derive(Clone, Copy)]
enum IrohSockets {
    Normal,
    Loopback(SocketAddr),
    RelayOnly,
}

async fn start_peer(
    network: &Network,
    secret: &Secret,
    n: u8,
    local_relay: Option<&str>,
    owner: Option<&iroh::SecretKey>,
    sockets: IrohSockets,
) -> TestResult<Peer> {
    let cfg = TomlConfigLoader::new_from_str(&candidate_config(network, secret, LABEL)?).unwrap();
    // Loopback is intentionally forbidden in user invitations; substitute it
    // only in this unprivileged self-test after validating the normal config.
    if let Some(endpoint) = local_relay {
        let mut peers = cfg.get_peers();
        peers[0].uri = endpoint.parse().unwrap();
        cfg.set_peers(peers);
    }
    cfg.set_dhcp(false);
    cfg.set_ipv4(Some(format!("10.253.249.{n}/24").parse().unwrap()));
    cfg.set_listeners(vec![]);
    let mut flags = cfg.get_flags();
    flags.no_tun = true;
    flags.disable_p2p = true;
    cfg.set_flags(flags);
    cfg.set_secure_mode(Some(
        process_secure_mode_cfg(SecureModeConfig {
            enabled: true,
            local_private_key: None,
            local_public_key: None,
        })
        .unwrap(),
    ));
    let mut instance = Instance::new(cfg);
    instance
        .get_global_ctx()
        .replace_stun_info_collector(Box::new(StunInfoCollector::new(vec![], vec![], vec![])));
    tokio::time::timeout(Duration::from_secs(15), instance.run())
        .await
        .unwrap()
        .unwrap();

    let transport = if let Some(host) = network.internet_id() {
        let seed = owner.map(|key| Zeroizing::new(key.to_bytes()));
        let manager = instance.get_peer_manager();
        let transport = match sockets {
            IrohSockets::Loopback(addr) => {
                let remote = iroh::EndpointAddr::new(host.parse()?).with_ip_addr(addr);
                let local = if owner.is_some() {
                    addr
                } else {
                    "127.0.0.1:0".parse()?
                };
                let builder = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
                    .clear_ip_transports()
                    .bind_addr(local)?;
                internet::MeshTransport::bind(seed.as_deref(), remote, manager, builder).await?
            }
            IrohSockets::RelayOnly => {
                let builder =
                    iroh::Endpoint::builder(iroh::endpoint::presets::N0).clear_ip_transports();
                internet::MeshTransport::bind(
                    seed.as_deref(),
                    iroh::EndpointAddr::new(host.parse()?),
                    manager,
                    builder,
                )
                .await?
            }
            IrohSockets::Normal => {
                internet::MeshTransport::start(seed.as_deref(), host, manager).await?
            }
        };
        Some(transport)
    } else {
        None
    };
    let (sender, packets) = mpsc::channel(8);
    instance
        .get_peer_manager()
        .add_packet_process_pipeline(Box::new(Arc::new(Capture(sender))))
        .await;
    Ok(Peer {
        instance,
        packets,
        transport,
    })
}

impl Peer {
    async fn wait_for(&self, host: u8, limit: Duration) -> TestResult<()> {
        let wanted = Ipv4Addr::new(10, 253, 249, host);
        tokio::time::timeout(limit, async {
            loop {
                let routes = self.instance.get_peer_manager().list_routes().await;
                if routes.iter().any(|r| {
                    r.peer_id != self.instance.peer_id()
                        && r.ipv4_addr
                            .as_ref()
                            .and_then(|v| v.address)
                            .is_some_and(|v| Ipv4Addr::from(v) == wanted)
                }) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(250)).await;
            }
        })
        .await
        .map_err(|_| "timed out waiting for the invited peer's virtual route")?;
        Ok(())
    }

    async fn send(&self, source: u8, dest: u8, seq: u16) -> TestResult<()> {
        self.instance
            .get_peer_manager()
            .send_msg_by_ip(
                ZCPacket::new_with_payload(&packet(source, dest, seq)),
                Ipv4Addr::new(10, 253, 249, dest).into(),
                true,
            )
            .await?;
        Ok(())
    }

    async fn shutdown(self) {
        let Peer {
            mut instance,
            transport,
            ..
        } = self;
        drop(transport);
        instance.clear_resources().await;
    }
}

async fn respond(peer: &mut Peer) -> TestResult<()> {
    // Respond exclusively to this example's exact application payload.
    loop {
        let data = tokio::time::timeout(Duration::from_secs(60), peer.packets.recv())
            .await?
            .ok_or("packet receiver closed")?;
        if data.len() != 44 {
            continue;
        }
        let seq = u16::from_be_bytes([data[42], data[43]]);
        if seq > COUNT || data != packet(2, 1, seq) {
            continue;
        }
        peer.send(1, 2, seq).await?;
        if seq == COUNT {
            // Permit the final encrypted response to leave before closing QUIC.
            tokio::time::sleep(Duration::from_secs(2)).await;
            return Ok(());
        }
    }
}

async fn ping(peer: &mut Peer, network: &Network) -> TestResult<()> {
    let mut times = Vec::new();
    let mut paths = std::collections::BTreeMap::new();
    // Sequence zero is a warmup; all subsequent attempts enter the loss count.
    for seq in 0..=COUNT {
        let expected = packet(1, 2, seq);
        let sent = Instant::now();
        peer.send(2, 1, seq).await?;
        let matched = tokio::time::timeout(Duration::from_millis(1500), async {
            while let Some(payload) = peer.packets.recv().await {
                if payload == expected {
                    return true;
                }
            }
            false
        })
        .await
        .unwrap_or(false);
        if seq > 0 {
            if matched {
                times.push(sent.elapsed().as_secs_f64() * 1000.0);
            }
            if let Some(host) = network.internet_id() {
                let path = peer
                    .transport
                    .as_ref()
                    .and_then(|t| t.path(&format!("iroh:{host}")));
                let path = path.unwrap_or(quicklan_core::adapter::PeerPath::Unknown);
                *paths.entry(format!("{path:?}")).or_insert(0usize) += 1;
            }
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    times.sort_by(f64::total_cmp);
    let received = times.len();
    println!(
        "Encrypted packet round trips: {received}/{COUNT}; lost: {}",
        usize::from(COUNT) - received
    );
    if !paths.is_empty() {
        println!("Selected iroh path during samples: {paths:?}");
    }
    if received == 0 {
        return Err("no verified echo returned".into());
    }
    println!(
        "RTT p50 {:.2} ms, p95 {:.2} ms",
        times[(received * 50).div_ceil(100) - 1],
        times[(received * 95).div_ceil(100) - 1]
    );
    if received != usize::from(COUNT) {
        return Err("packet loss during probe".into());
    }
    Ok(())
}

fn invite(endpoint: &str) -> TestResult<Invitation> {
    Ok(Invitation::new(
        Network {
            id: random_hex(16)?,
            label: LABEL.into(),
            subnet: SUBNET.into(),
            policy: Policy::Assisted,
            bootstrap: vec![Bootstrap {
                endpoint: endpoint.to_owned(),
                operator: if endpoint.starts_with("iroh://") {
                    quicklan_core::model::INTERNET_OPERATOR
                } else {
                    "Explicit test target"
                }
                .into(),
            }],
        },
        Secret::generate()?,
    ))
}

fn write_invite(path: &Path, invitation: &Invitation) -> TestResult<()> {
    let token = invitation.encode()?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(token.as_bytes())?;
    file.sync_all()?;
    Ok(())
}

#[tokio::main]
async fn main() -> TestResult<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().ok_or(
        "explicit endpoint, --local, --iroh-loopback, --iroh-public, --iroh-relay, --iroh-host FILE or --iroh-join required",
    )?;
    if mode == "--iroh-join" {
        // Limit stdin before parsing. Never print the disposable bearer token.
        let mut text = Zeroizing::new(String::new());
        std::io::stdin()
            .take(MAX_TOKEN_BYTES as u64 + 1)
            .read_to_string(&mut text)?;
        let invitation = Invitation::parse(&text)?;
        if invitation.network.label != LABEL
            || invitation.network.subnet != SUBNET
            || invitation.network.bootstrap.len() != 1
            || invitation.network.internet_id().is_none()
        {
            return Err("expected an iroh compatibility-test invitation".into());
        }
        let mut client = start_peer(
            &invitation.network,
            &invitation.credential,
            2,
            None,
            None,
            IrohSockets::Normal,
        )
        .await?;
        let result = async {
            client.wait_for(1, Duration::from_secs(90)).await?;
            ping(&mut client, &invitation.network).await
        }
        .await;
        client.shutdown().await;
        return result;
    }
    let owner = matches!(
        mode.as_str(),
        "--iroh-host" | "--iroh-public" | "--iroh-loopback" | "--iroh-relay"
    )
    .then(iroh::SecretKey::generate);
    let sockets = match mode.as_str() {
        "--iroh-loopback" => IrohSockets::Loopback(UdpSocket::bind("127.0.0.1:0")?.local_addr()?),
        "--iroh-relay" => IrohSockets::RelayOnly,
        _ => IrohSockets::Normal,
    };
    let relay = if mode == "--local" {
        Some(local_relay().await)
    } else {
        None
    };
    let local = relay.as_ref().map(|(_, s)| s.as_str());
    let endpoint = match (owner.as_ref(), local) {
        (Some(owner), _) => format!("iroh://{}", owner.public()),
        (_, Some(_)) => "tcp://192.0.2.1:11010".to_owned(),
        _ => mode.clone(),
    };
    let invitation = invite(&endpoint)?;
    let mut host = start_peer(
        &invitation.network,
        &invitation.credential,
        1,
        local,
        owner.as_ref(),
        sockets,
    )
    .await?;
    let result = if mode == "--iroh-host" {
        let path = args
            .next()
            .ok_or("--iroh-host requires a new invitation file in a private directory")?;
        write_invite(Path::new(&path), &invitation)?;
        println!("Host ready. Waiting for the disposable test invitation to be joined.");
        let result = async {
            host.wait_for(2, Duration::from_secs(300)).await?;
            respond(&mut host).await
        }
        .await;
        fs::remove_file(path)?;
        result
    } else {
        let mut client = start_peer(
            &invitation.network,
            &invitation.credential,
            2,
            local,
            None,
            sockets,
        )
        .await?;
        let result = async {
            tokio::try_join!(
                host.wait_for(2, Duration::from_secs(90)),
                client.wait_for(1, Duration::from_secs(90))
            )?;
            tokio::try_join!(respond(&mut host), ping(&mut client, &invitation.network))?;
            Ok(())
        }
        .await;
        client.shutdown().await;
        result
    };
    println!(
        "Bidirectional encrypted application packets: {}",
        result.is_ok()
    );
    host.shutdown().await;
    if let Some((mut relay, _)) = relay {
        relay.clear_resources().await;
    }
    result
}
