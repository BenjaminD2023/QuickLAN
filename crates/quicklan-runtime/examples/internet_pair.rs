//! Cross-runner acceptance for the installed helper, its TUN, and real OS sockets.
use quicklan_core::{
    adapter::PeerPath,
    helper::HelperRequest,
    invitation::{Invitation, MAX_TOKEN_BYTES},
    model::{random_hex, Bootstrap, Network, Policy, Secret, INTERNET_OPERATOR},
    runtime::{NetworkRuntime, RuntimeEvent},
};
use quicklan_runtime::DesktopRuntime;
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LABEL: &str = "QuickLAN installed acceptance";
const SUBNET: &str = "10.253.249.0/24";
const PORT: u16 = 39192;

fn probe(mode: &str, addr: Ipv4Addr) -> Command {
    let mut cmd = Command::new(if cfg!(windows) { "python" } else { "python3" });
    cmd.args([
        "scripts/service-probe.py",
        mode,
        "--address",
        &addr.to_string(),
    ]);
    cmd
}

struct Server(Child);
impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct State {
    local: Option<Ipv4Addr>,
    friend: Option<(Ipv4Addr, PeerPath)>,
}
impl State {
    fn refresh(&mut self, runtime: &mut DesktopRuntime) -> Result<()> {
        for event in runtime.poll() {
            match event {
                RuntimeEvent::Failed(e) => return Err(e.into()),
                RuntimeEvent::Stopped => return Err("helper stopped unexpectedly".into()),
                RuntimeEvent::State { virtual_ip, peers } => {
                    self.local = virtual_ip.map(|ip| ip.parse()).transpose()?;
                    self.friend = peers.into_iter().find_map(|p| {
                        if !matches!(p.path, PeerPath::Direct | PeerPath::Relayed) {
                            return None;
                        }
                        Some((p.virtual_ip?.parse().ok()?, p.path))
                    });
                }
                RuntimeEvent::Joining => (),
            }
        }
        Ok(())
    }
}

fn write_invite(invite: &Invitation) -> Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut out = options.open("pair/invite.tmp")?;
    out.write_all(invite.encode()?.as_bytes())?;
    out.sync_all()?;
    drop(out);
    fs::rename("pair/invite.tmp", "pair/invite")?;
    Ok(())
}

fn exercise(runtime: &mut DesktopRuntime, invitation: &Invitation, host: bool) -> Result<()> {
    let mut state = State {
        local: None,
        friend: None,
    };
    let started = Instant::now();
    while state.local.is_none() && started.elapsed() < Duration::from_secs(90) {
        state.refresh(runtime)?;
        thread::sleep(Duration::from_millis(200));
    }
    state
        .local
        .ok_or("no OS virtual address from installed helper")?;
    if host {
        write_invite(invitation)?;
        println!("Installed host helper is ready for the other runner.");
    }
    let deadline = Instant::now() + Duration::from_secs(if host { 300 } else { 120 });
    let (local, friend, path) = loop {
        state.refresh(runtime)?;
        if let (Some(local), Some((friend, path))) = (state.local, state.friend) {
            if local != friend {
                break (local, friend, path);
            }
        }
        if Instant::now() >= deadline {
            return Err("no route to a distinct remote virtual IP".into());
        }
        thread::sleep(Duration::from_millis(200));
    };
    println!("Installed helper assigned {local}; remote {friend}; initial path {path:?}.");
    let completion = Sha256::new()
        .chain_update(b"QuickLAN installed test completion")
        .chain_update(invitation.credential.expose().as_bytes())
        .finalize();
    if host {
        let ack = TcpListener::bind((local, PORT))?;
        ack.set_nonblocking(true)?;
        let mut server = Server(
            probe("server", local)
                .args(["--seconds", "300"])
                .stdout(Stdio::null())
                .spawn()?,
        );
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(300) {
            state.refresh(runtime)?;
            if server.0.try_wait()?.is_some() {
                return Err("TCP/UDP probe listener exited".into());
            }
            match ack.accept() {
                Ok((mut conn, addr)) => {
                    if state.friend.is_none_or(|(ip, _)| addr.ip() != ip) {
                        continue;
                    }
                    conn.set_read_timeout(Some(Duration::from_secs(5)))?;
                    let mut received = [0; 32];
                    conn.read_exact(&mut received)?;
                    if received != completion[..] {
                        return Err("invalid test completion".into());
                    }
                    conn.write_all(b"OK")?;
                    println!("Confirmed remote TCP/UDP completion through the host virtual adapter; selected path {:?}.",state.friend.unwrap().1);
                    thread::sleep(Duration::from_secs(1));
                    return Ok(());
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => (),
                Err(e) => return Err(e.into()),
            }
            thread::sleep(Duration::from_millis(100));
        }
        Err("timed out waiting for the other runner to complete its virtual-IP checks".into())
    } else {
        // Both drivers start when their route appears. The Linux application can
        // take another moment to bind after the guest first sees the route.
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            let check = probe("client", friend).output()?;
            if check.status.success() {
                print!("{}", String::from_utf8(check.stdout)?);
                break;
            }
            if Instant::now() >= deadline {
                return Err("TCP/UDP payload check failed".into());
            }
            thread::sleep(Duration::from_millis(250));
        }
        let measured = probe("latency", friend)
            .args(["--rtt-timeout-ms", "2000"])
            .output()?;
        if !measured.status.success() {
            return Err("no successful virtual-IP RTT samples".into());
        }
        let metrics: serde_json::Value = serde_json::from_slice(&measured.stdout)?;
        println!("Virtual-IP UDP RTT: {metrics}");
        if metrics["received"].as_u64().unwrap_or(0) == 0 {
            return Err("no measured RTT samples".into());
        }
        state.refresh(runtime)?;
        let (_, end_path) = state
            .friend
            .filter(|(ip, _)| *ip == friend)
            .ok_or("peer disappeared during RTT samples")?;
        println!("Selected path after measurement: {end_path:?}.");
        let mut conn =
            TcpStream::connect_timeout(&SocketAddr::from((friend, PORT)), Duration::from_secs(10))?;
        conn.set_read_timeout(Some(Duration::from_secs(10)))?;
        conn.write_all(&completion)?;
        let mut ok = [0; 2];
        conn.read_exact(&mut ok)?;
        if ok != *b"OK" {
            return Err("remote confirmation failed".into());
        }
        Ok(())
    }
}

fn main() -> Result<()> {
    if std::env::var("CI").as_deref() != Ok("true") || !quicklan_ipc::is_elevated() {
        return Err("requires an elevated, disposable CI runner".into());
    }
    let mut args = std::env::args().skip(1);
    let path = Path::new(&args.next().ok_or("missing installed helper path")?).canonicalize()?;
    let mode = args.next().ok_or("expected host or guest")?;
    let (invitation, key) = match mode.as_str() {
        "host" => {
            let owner = Secret::generate()?;
            let network = Network {
                id: random_hex(16)?,
                label: LABEL.into(),
                subnet: SUBNET.into(),
                policy: Policy::Assisted,
                bootstrap: vec![Bootstrap {
                    endpoint: format!("iroh://{}", owner.endpoint_id()?),
                    operator: INTERNET_OPERATOR.into(),
                }],
            };
            (Invitation::new(network, Secret::generate()?), Some(owner))
        }
        "guest" => {
            let mut token = String::new();
            std::io::stdin()
                .take(MAX_TOKEN_BYTES as u64 + 1)
                .read_to_string(&mut token)?;
            let invite = Invitation::parse(&token)?;
            if invite.network.label != LABEL
                || invite.network.subnet != SUBNET
                || invite.network.internet_id().is_none()
            {
                return Err("expected a disposable installed acceptance invitation".into());
            }
            (invite, None)
        }
        _ => return Err("expected host or guest".into()),
    };
    let digest = format!("{:x}", Sha256::digest(fs::read(&path)?));
    let mut runtime = DesktopRuntime::new(path, digest);
    runtime.start(HelperRequest::Start {
        protocol: 1,
        session_id: random_hex(16)?,
        network: invitation.network.clone(),
        credential: invitation.credential.clone(),
        host_key: key,
        nickname: format!("Installed {mode}"),
    })?;
    let result = exercise(&mut runtime, &invitation, mode == "host");
    if mode == "host" {
        let _ = fs::remove_file("pair/invite");
    }
    runtime.stop()?;
    let deadline = Instant::now() + Duration::from_secs(25);
    while Instant::now() < deadline {
        for event in runtime.poll() {
            match event {
                RuntimeEvent::Stopped => return result,
                RuntimeEvent::Failed(e) => return Err(e.into()),
                _ => (),
            }
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("installed helper failed to shut down cleanly".into())
}
