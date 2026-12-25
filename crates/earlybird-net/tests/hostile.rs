//! What strangers can do to someone whose address they know: connect as often as they like, and send whatever they like.

mod people;

use std::time::Duration;

use earlybird_core::SecretKey;
use earlybird_net::{Client, InviteCode};
use iroh::endpoint::{Connection, PortmapperConfig, RelayMode, presets};
use iroh::{Endpoint, EndpointAddr};
use people::{friends, members, person, say, texts, wait};
use tokio::time::timeout;

const ALPN: &[u8] = b"earlybird/2";

/// Random enough to be a nuisance, and the same each time.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn bytes(&mut self, count: usize) -> Vec<u8> {
        (0..count).map(|_| (self.roll() >> 32) as u8).collect()
    }
}

/// Someone new each time, as keys cost nothing.
async fn stranger() -> Endpoint {
    let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).clear_ip_transports();
    let builder = builder.bind_addr("127.0.0.1:0").unwrap().portmapper_config(PortmapperConfig::Disabled);
    builder.secret_key(SecretKey::generate()).bind().await.unwrap()
}

async fn attack(to: EndpointAddr, mut dice: Dice, way: u64) -> Option<(Endpoint, Connection)> {
    let me = stranger().await;
    let connection = timeout(Duration::from_secs(10), me.connect(to, ALPN)).await.ok()?.ok()?;
    let _ = timeout(Duration::from_secs(5), async {
        let (mut send, _recv) = connection.open_bi().await?;
        match way % 6 {
            // Claims that eight megabytes follow, and sends nothing.
            0 => send.write_all(&(8u32 << 20).to_le_bytes()).await?,
            // Claims more than is allowed.
            1 => send.write_all(&u32::MAX.to_le_bytes()).await?,
            // Every kind of message there is and some there are not, with nonsense in them.
            2 => {
                for kind in 0..=255u8 {
                    let mut said = vec![kind];
                    said.extend(dice.bytes(1 + kind as usize * 7));
                    send.write_all(&(said.len() as u32).to_le_bytes()).await?;
                    send.write_all(&said).await?;
                }
            }
            // The same, as sound and pictures of a call.
            3 => {
                send.write_all(&1u32.to_le_bytes()).await?;
                for kind in 0..=255u8 {
                    let mut said = vec![kind];
                    said.extend(dice.bytes(kind as usize * 4));
                    let _ = connection.send_datagram(said.into());
                }
                for start in [&b"nonsense"[..], b"", &[0; 8]] {
                    let mut screen = connection.open_uni().await?;
                    screen.write_all(start).await?;
                    screen.write_all(&dice.bytes(5000)).await?;
                }
            }
            // Asks for pictures and files that it may not have.
            4 => {
                send.write_all(&1u32.to_le_bytes()).await?;
                for ask in [dice.bytes(32), vec![0; 32], vec![0xFF; 32], dice.bytes(3)] {
                    let (mut send, mut recv) = connection.open_bi().await?;
                    send.write_all(&ask).await?;
                    send.write_all(&dice.bytes(500)).await?;
                    send.finish()?;
                    let got = timeout(Duration::from_millis(300), recv.read_to_end(100_000)).await;
                    if let Ok(Ok(got)) = got {
                        assert!(got.iter().all(|byte| *byte == 0), "it was given something: {got:?}");
                    }
                }
            }
            // Only stands there.
            _ => send.write_all(&[1]).await?,
        }
        anyhow::Ok(())
    })
    .await;
    Some((me, connection))
}

fn address(client: &Client, server: earlybird_core::ServerId) -> EndpointAddr {
    InviteCode::parse(&client.invite_code(server).unwrap()).unwrap().address
}

#[test]
fn a_crowd_of_strangers_gets_nothing_and_stops_nothing() {
    let ((_a, ada), (_b, bo)) = (person("Ada"), person("Bo"));
    let server = friends(&[&ada, &bo]);
    say(&ada, server, "between us");
    wait("Bo to have it", || texts(&bo, server).len() == 1);

    let runtime = tokio::runtime::Runtime::new().unwrap();
    let to = address(&ada, server);
    let crowd = runtime.block_on(async {
        let mut crowd = Vec::new();
        for round in 0..10u64 {
            let attacks = (0..8u64).map(|n| tokio::spawn(attack(to.clone(), Dice(round * 8 + n + 1), round * 8 + n)));
            for one in attacks.collect::<Vec<_>>() {
                crowd.extend(one.await.unwrap());
            }
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
        crowd
    });
    assert!(crowd.len() > 60, "only {} got in", crowd.len());
    let still = crowd.iter().filter(|(_, connection)| connection.close_reason().is_none()).count();
    assert!(still <= 33, "{still} strangers are still there");

    // Nothing of it stays, and friends notice nothing, not even someone who is new.
    assert_eq!((members(&ada, server), texts(&ada, server)), (2, vec!["between us".to_owned()]));
    say(&bo, server, "still here?");
    wait("Ada to read it", || texts(&ada, server).len() == 2);
    let (_c, cy) = person("Cy");
    people::join(&cy, &ada, server);
    wait("Cy to read everything", || texts(&cy, server).len() == 2);
}

#[test]
fn nothing_someone_writes_reaches_into_the_database() {
    let ((dir, ada), (_b, bo)) = (person("Ada"), person("Bo'); DROP TABLE events; --"));
    let server = friends(&[&ada, &bo]);
    let attacks = [
        "'); DROP TABLE events; --",
        "\" OR 1=1; DELETE FROM meta; --",
        "x' UNION SELECT value FROM meta --",
        "\u{0}'; VACUUM; --",
        "<img src=x onerror=alert(1)> {{7*7}} ${jndi:ldap://x} %s%n ../../x",
    ];
    let before = texts(&ada, server).len();
    for text in attacks {
        let channel = people::channel(&bo, server);
        // Some of these signs may not be in a message at all.
        let _ = bo.act(server, |node| node.post(server, channel, text, None));
    }
    say(&bo, server, "the last one");
    wait("Ada to have them", || texts(&ada, server).last().is_some_and(|text| text == "the last one"));
    let told = texts(&ada, server);
    assert!(told.len() >= before + 4, "{told:?}");
    assert!(told.contains(&attacks[0].to_owned()), "it is only text: {told:?}");

    // All of it is there again after a start.
    drop(ada);
    let ada = people::open(dir.path());
    assert_eq!(texts(&ada, server), told);
    assert_eq!(members(&ada, server), 2);
}
