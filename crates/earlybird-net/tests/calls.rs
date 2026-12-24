//! Guests in a voice channel, and copies of a later version, over real connections on this computer.

mod people;

use std::time::Duration;

use earlybird_core::{EventId, Key, ServerId};
use earlybird_net::{Client, Update};
use iroh::endpoint::{RelayMode, presets};
use iroh::{Endpoint, EndpointAddr};
use people::{friends, join, key, lounge, person, wait};

fn there(client: &Client, server: ServerId, channel: EventId) -> Vec<Key> {
    client.voice_members(server, channel).into_iter().map(|member| member.key).collect()
}

/// Uses an invitation to a call, and goes in.
fn visit(client: &Client, code: &str) -> (ServerId, EventId) {
    let place = client.visit(code).recv_blocking().unwrap().unwrap();
    assert_eq!((place.server_name.as_str(), place.channel_name.as_str()), ("Friends", "Lounge"));
    client.join_voice(place.server, place.channel, false, false).unwrap();
    (place.server, place.channel)
}

/// Whether what `from` says gets to `to`.
fn hears(to: &Client, from: &Client) -> bool {
    let (heard, said) = (to.voice_heard(), from.voice_said());
    while heard.try_recv().is_ok() {}
    for number in 0..25 {
        let _ = said.try_send((number, vec![7; 90], None));
        std::thread::sleep(Duration::from_millis(20));
        while let Ok((who, _, packet)) = heard.try_recv() {
            if who == key(from) && packet == [7; 90] {
                return true;
            }
        }
    }
    false
}

#[test]
fn a_guest_talks_with_everyone_in_the_channel_and_sees_nothing_else() {
    let people = ["Ada", "Bo", "Cy", "Dee", "Eve"].map(person);
    let [ada, bo, cy, dee, eve] = people.each_ref().map(|(_, client)| client);
    let server = friends(&[ada, bo, dee]);
    let channel = lounge(ada, server);
    assert!(ada.invite_guest().recv_blocking().unwrap().is_err(), "there is no call to invite them to");
    ada.join_voice(server, channel, false, false).unwrap();
    bo.join_voice(server, channel, false, false).unwrap();
    wait("Ada and Bo to meet", || there(ada, server, channel).len() == 1);

    let code = ada.invite_guest().recv_blocking().unwrap().unwrap();
    assert!(code.starts_with("Earlybird/+"), "{code}");
    assert_eq!(visit(cy, &code), (server, channel));
    let all = |client: &Client, others: &[&Client]| {
        let there = there(client, server, channel);
        there.len() == others.len() && others.iter().all(|other| there.contains(&key(other)))
    };
    wait("Cy to see Ada and Bo", || all(cy, &[ada, bo]));
    wait("Ada and Bo to see Cy", || all(ada, &[bo, cy]) && all(bo, &[ada, cy]));
    assert_eq!(bo.guest_name(&key(cy)).as_deref(), Some("Cy"));
    assert_eq!(bo.let_in_by(&key(cy)), Some(key(ada)));
    assert_eq!(cy.guest_name(&key(bo)).as_deref(), Some("Bo"));
    assert!(hears(bo, cy) && hears(cy, bo) && hears(cy, ada));

    // It is all they get.
    assert!(cy.node().server(&server).is_none() && cy.node().my_servers().is_empty());
    assert!(!ada.node().server(&server).unwrap().members.contains_key(&key(cy)));
    assert!(cy.invite_guest().recv_blocking().unwrap().is_err(), "guests bring no guests");
    assert!(!cy.may_put_out(&key(bo)));

    // Dee, a member, comes later. So does Eve, another guest with the same code.
    dee.join_voice(server, channel, false, false).unwrap();
    wait("Cy and Dee to meet", || all(cy, &[ada, bo, dee]) && all(dee, &[ada, bo, cy]));
    visit(eve, &code);
    wait("the guests to meet", || all(cy, &[ada, bo, dee, eve]) && all(eve, &[ada, bo, cy, dee]));
    assert!(hears(eve, cy) && hears(dee, eve));

    // Whoever invited them leaves the call. The others stay together.
    ada.leave_voice();
    wait("Ada to be gone", || all(cy, &[bo, dee, eve]));
    assert!(hears(cy, bo));

    // They leave, and nobody stays connected to them.
    cy.leave_voice();
    assert!(cy.visiting().is_none());
    wait("Cy to be gone", || !there(bo, server, channel).contains(&key(cy)) && !bo.is_online(&key(cy)));
    wait("Cy to be alone", || !cy.is_online(&key(bo)));
}

#[test]
fn a_guest_who_is_put_out_stays_out() {
    let people = ["Ada", "Bo", "Cy", "Dee"].map(person);
    let [ada, bo, cy, dee] = people.each_ref().map(|(_, client)| client);
    let server = friends(&[ada, bo, dee]);
    let channel = lounge(ada, server);
    // Bo, a plain member, lets Cy in.
    bo.join_voice(server, channel, false, false).unwrap();
    ada.join_voice(server, channel, false, false).unwrap();
    let code = bo.invite_guest().recv_blocking().unwrap().unwrap();
    visit(cy, &code);
    let guest = key(cy);
    wait("everyone to meet", || there(ada, server, channel).len() == 2 && there(cy, server, channel).len() == 2);
    assert!(bo.may_put_out(&guest) && ada.may_put_out(&guest), "whoever let them in may, and the owner");

    let news = cy.updates();
    ada.put_out(&guest).unwrap();
    wait("Cy to be out", || cy.voice().is_none() && cy.visiting().is_none());
    assert!(std::iter::from_fn(|| news.try_recv().ok()).any(|update| matches!(update, Update::VisitOver)));
    wait("the others to see it", || {
        !there(ada, server, channel).contains(&guest) && !there(bo, server, channel).contains(&guest)
    });
    let again = cy.visit(&code).recv_blocking().unwrap().unwrap_err().to_string();
    assert!(again.contains("no longer good"), "{again}");
    // Someone who was not there when it happened hears of it.
    dee.join_voice(server, channel, false, false).unwrap();
    wait("Dee to be there", || there(ada, server, channel).contains(&key(dee)));

    // A new invitation is a new start.
    let code = bo.invite_guest().recv_blocking().unwrap().unwrap();
    visit(cy, &code);
    wait("Cy to be back", || [ada, bo, dee].iter().all(|client| there(client, server, channel).contains(&guest)));

    // Banned from the server, they are out as well, and no invitation helps.
    ada.act(server, |node| node.remove_member(server, guest, true, "")).unwrap();
    wait("Cy to be out of it", || {
        cy.voice_members(server, channel).is_empty()
            && [ada, bo, dee].iter().all(|client| !there(client, server, channel).contains(&guest))
    });
    let code = bo.invite_guest().recv_blocking().unwrap().unwrap();
    assert!(cy.visit(&code).recv_blocking().unwrap().is_err());
}

#[test]
fn a_guest_goes_with_whoever_let_them_in() {
    let people = ["Ada", "Bo", "Cy"].map(person);
    let [ada, bo, cy] = people.each_ref().map(|(_, client)| client);
    let server = friends(&[ada, bo]);
    let channel = lounge(ada, server);
    ada.join_voice(server, channel, false, false).unwrap();
    bo.join_voice(server, channel, false, false).unwrap();
    visit(cy, &bo.invite_guest().recv_blocking().unwrap().unwrap());
    wait("everyone to meet", || there(ada, server, channel).len() == 2);
    let member = key(bo);
    ada.act(server, |node| node.remove_member(server, member, false, "")).unwrap();
    wait("both to be gone", || there(ada, server, channel).is_empty());
}

#[test]
fn someone_on_the_server_goes_in_as_themselves() {
    let people = ["Ada", "Bo"].map(person);
    let [ada, bo] = people.each_ref().map(|(_, client)| client);
    let server = ada.create_server("Friends").unwrap();
    join(bo, ada, server);
    let channel = lounge(ada, server);
    ada.join_voice(server, channel, false, false).unwrap();
    let code = ada.invite_guest().recv_blocking().unwrap().unwrap();
    visit(bo, &code);
    wait("both to be there", || there(ada, server, channel) == [key(bo)] && there(bo, server, channel) == [key(ada)]);
    assert!(bo.visiting().is_none() && ada.let_in_by(&key(bo)).is_none());
    assert!(ada.visit(&code).recv_blocking().unwrap().is_err(), "it is Ada's own");
    let wrong = bo.visit("Earlybird/+KJEvSVbhk").recv_blocking().unwrap().unwrap_err().to_string();
    assert!(wrong.contains("no such invitation"), "{wrong}");
}

/// What a later version may say is passed over. It is no reason to hang up.
#[test]
fn messages_nobody_knows_yet_are_skipped() {
    let (_a, ada) = person("Ada");
    let server = ada.create_server("Friends").unwrap();
    let text = ada.invite_code(server).unwrap();
    let address: EndpointAddr = earlybird_net::InviteCode::parse(&text).unwrap().address;
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
    runtime.block_on(async {
        let endpoint = Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .clear_ip_transports()
            .bind_addr("127.0.0.1:0")
            .unwrap()
            .bind()
            .await
            .unwrap();
        assert!(endpoint.connect(address.clone(), b"earlybird/1").await.is_err(), "0.1.0 is too old to talk to");
        let connection = endpoint.connect(address, b"earlybird/2").await.unwrap();
        let later = *endpoint.id().as_bytes();
        let (mut send, _recv) = connection.open_bi().await.unwrap();
        // A message of a kind that is not there yet, one that is cut short, and an empty one.
        for unknown in [&[99, 1, 2, 3][..], &[1, 5], &[]] {
            send.write_all(&(unknown.len() as u32).to_le_bytes()).await.unwrap();
            send.write_all(unknown).await.unwrap();
        }
        connection.send_datagram(vec![99, 4, 5].into()).unwrap();
        for _ in 0..50 {
            tokio::time::sleep(Duration::from_millis(20)).await;
            assert!(connection.close_reason().is_none(), "Ada hung up");
        }
        assert!(ada.is_online(&later));
        // One that says it is far too large is another matter.
        send.write_all(&u32::MAX.to_le_bytes()).await.unwrap();
        tokio::time::timeout(Duration::from_secs(5), connection.closed()).await.expect("Ada should hang up");
        endpoint.close().await;
    });
}
