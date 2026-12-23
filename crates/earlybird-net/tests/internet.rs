//! The path the app really uses: iroh's public relays and address lookup.
//!
//! These need the internet and show this computer's network address to those
//! servers, so they only run when asked for:
//!
//!     cargo test -p earlybird-net --test internet -- --ignored --nocapture

use std::net::IpAddr;
use std::path::Path;
use std::time::{Duration, Instant};

use earlybird_core::{Key, Node, ServerId};
use earlybird_net::{Client, InviteCode, Reach};
use iroh::endpoint::presets;
use iroh::{Endpoint, EndpointAddr, PublicKey};
use tempfile::TempDir;

/// Public servers can take a while, and a failed dial backs off for up to a minute.
const PATIENCE: Duration = Duration::from_secs(120);

fn open(dir: &Path) -> Client {
    Client::start(dir, Reach::Internet).unwrap()
}

/// Waits for something and prints how long it took.
fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !done() {
        assert!(started.elapsed() < PATIENCE, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
    println!("  {what}: {:.1}s", started.elapsed().as_secs_f32());
}

fn key(client: &Client) -> Key {
    client.node().me()
}

fn texts(client: &Client, server: ServerId) -> Vec<String> {
    let node = client.node();
    let Some(state) = node.server(&server) else { return Vec::new() };
    let Some(general) = state.channels.first() else { return Vec::new() };
    state.messages(&general.id).iter().map(|m| m.text.clone()).collect()
}

fn say(client: &Client, server: ServerId, text: &str) {
    let channel = client.node().server(&server).unwrap().channels[0].id;
    client.act(server, |node| node.post(server, channel, text, None)).unwrap();
}

/// Whether an address can be reached from outside this home or office.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_private() || v4.is_loopback() || v4.is_link_local()),
        IpAddr::V6(v6) => !(v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local()),
    }
}

/// Leaves only the friend's identity, as if every address we knew had changed.
fn forget_address(dir: &Path, friend: Key) {
    let bare = EndpointAddr::new(PublicKey::from_bytes(&friend).unwrap());
    Node::open(dir).unwrap().set_peer_hint(&friend, &postcard::to_stdvec(&bare).unwrap()).unwrap();
}

#[test]
#[ignore = "needs the internet"]
fn friends_meet_and_find_each_other_again() {
    let (ada_dir, bo_dir) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let (ada, bo) = (open(ada_dir.path()), open(bo_dir.path()));
    ada.set_display_name("Ada").unwrap();
    bo.set_display_name("Bo").unwrap();
    let server = ada.create_server("Friends").unwrap();

    // An invite is only any use from another home once it names a relay.
    let mut code = String::new();
    wait("an invite that names a relay", || {
        code = ada.invite_code(server).unwrap();
        InviteCode::parse(&code).unwrap().address.relay_urls().next().is_some()
    });
    let address = InviteCode::parse(&code).unwrap().address;
    println!(
        "  the invite has {} relay and {} direct addresses; a public one among them: {}",
        address.relay_urls().count(),
        address.ip_addrs().count(),
        address.ip_addrs().any(|a| is_public(a.ip())),
    );

    bo.join(&code).unwrap();
    wait("Bo to join", || bo.node().my_servers().contains(&server));
    say(&bo, server, "hello");
    wait("Bo's message to reach Ada", || texts(&ada, server) == ["hello"]);

    // Close both and forget the addresses: identity alone has to be enough.
    let (ada_key, bo_key) = (key(&ada), key(&bo));
    drop((ada, bo));
    forget_address(ada_dir.path(), bo_key);
    forget_address(bo_dir.path(), ada_key);
    let (ada, bo) = (open(ada_dir.path()), open(bo_dir.path()));
    wait("them to find each other by identity alone", || ada.is_online(&bo_key) && bo.is_online(&ada_key));
    say(&ada, server, "welcome back");
    wait("Ada's message to reach Bo", || texts(&bo, server) == ["hello", "welcome back"]);
}

/// When two routers will not let a direct connection through, everything goes
/// by way of a relay. Turning direct connections off forces that here.
#[test]
#[ignore = "needs the internet"]
fn the_relay_can_carry_everything() {
    const PROTOCOL: &[u8] = b"earlybird-test";
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(async {
        let relay_only = || async {
            let builder = Endpoint::builder(presets::N0).clear_ip_transports().alpns(vec![PROTOCOL.to_vec()]);
            builder.bind().await.unwrap()
        };
        let (ada, bo) = (relay_only().await, relay_only().await);
        let started = Instant::now();
        tokio::time::timeout(PATIENCE, ada.online()).await.expect("no relay reachable");
        println!("  connected to a relay: {:.1}s", started.elapsed().as_secs_f32());
        assert_eq!(ada.addr().ip_addrs().count(), 0);

        let echo = tokio::spawn({
            let ada = ada.clone();
            async move {
                let connection = ada.accept().await.unwrap().await.unwrap();
                let (mut send, mut receive) = connection.accept_bi().await.unwrap();
                let heard = receive.read_to_end(64 * 1024).await.unwrap();
                send.write_all(&heard).await.unwrap();
                send.finish().unwrap();
                connection.closed().await;
            }
        });

        let started = Instant::now();
        let message = vec![7u8; 48 * 1024];
        let exchange = async {
            let connection = bo.connect(ada.addr(), PROTOCOL).await.unwrap();
            let (mut send, mut receive) = connection.open_bi().await.unwrap();
            send.write_all(&message).await.unwrap();
            send.finish().unwrap();
            let back = receive.read_to_end(64 * 1024).await.unwrap();
            connection.close(0u32.into(), b"done");
            back
        };
        let back = tokio::time::timeout(PATIENCE, exchange).await.expect("the relay did not deliver");
        assert_eq!(back, message);
        println!("  48 KB there and back through the relay: {:.1}s", started.elapsed().as_secs_f32());
        echo.await.unwrap();
        ada.close().await;
        bo.close().await;
    });
}
