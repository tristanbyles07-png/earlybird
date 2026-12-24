//! Changing to a newer version from the pop-up, and being installed: with a stand-in for GitHub on this computer, and
//! places of the test's own for the program and its icons.

mod desk;

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use desk::{Desk, pause, until};
use sha2::{Digest, Sha256};
use tempfile::TempDir;

const SIZE: (u32, u32) = (1100, 760);

/// A copy of the app in `folder`, as if downloaded there.
fn downloaded(folder: &Path) -> PathBuf {
    let program = folder.join("earlybird.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_earlybird"), &program).unwrap();
    program
}

/// Offers `program` as version 9.9.9, with the checksum of `promised`, for as long as the test runs. Has no answer the
/// first time, as when there is no connection yet.
fn offer(program: Vec<u8>, promised: &[u8]) -> (&'static str, String) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let digest: String = Sha256::digest(promised).iter().map(|byte| format!("{byte:02x}")).collect();
    let feed = serde_json::json!({
        "tag_name": "v9.9.9",
        "body": "### New\n\n- **Roles** with places of their own\n- Updates from a pop-up",
        "assets": [{
            "name": "earlybird.exe",
            "size": program.len(),
            "browser_download_url": format!("{address}/files/earlybird.exe"),
            "digest": format!("sha256:{digest}"),
        }],
    });
    std::thread::spawn(move || {
        drop(listener.accept());
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let asked = lines.next().unwrap_or_default();
            lines.find(String::is_empty);
            let feed = feed.to_string();
            let body = if asked.contains("/latest") { feed.as_bytes() } else { &program };
            let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
            let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
        }
    });
    ("EARLYBIRD_TEST_UPDATES", address)
}

/// Windows opens a terminal for a program that says it is a console one.
#[test]
fn no_terminal_opens_with_it() {
    let program = std::fs::read(env!("CARGO_BIN_EXE_earlybird")).unwrap();
    let at = |place: usize| u32::from_le_bytes(program[place..place + 4].try_into().unwrap()) as usize;
    let header = at(0x3c);
    assert_eq!(&program[header..header + 4], b"PE\0\0");
    assert_eq!(program[header + 92], 2, "2 is a program with windows, 3 a console one");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_newer_version_takes_over() {
    let folder = TempDir::new().unwrap();
    let program = downloaded(folder.path());
    // The same program with something behind it, so that it can be told apart.
    let newer = [std::fs::read(&program).unwrap(), b"newer".to_vec()].concat();
    let ada = Desk::open_program(&program, "updates", "ada", SIZE, &[offer(newer.clone(), &newer)]);
    ada.go_by("Ada");
    until("the pop-up is there", || ada.part("update-now").is_some());
    pause(300);
    ada.picture("offer");
    ada.press("later");
    pause(900);
    assert!(ada.part("update-now").is_none(), "it asks once");

    // Later, from the settings.
    ada.key("ctrl-,");
    pause(300);
    ada.click("Updates");
    pause(200);
    ada.picture("settings");
    ada.press("update-now");
    ada.reopened();
    assert!(std::fs::read(&program).unwrap() == newer, "the new version is not in place");
    until("Ada is still Ada", || ada.shows("Create a server") && !ada.shows("Your name"));
    until("the old version is cleared up", || !program.with_extension("old").exists());
    assert!(!program.with_extension("new").exists());
    ada.quit_and_free(&program);
}

#[test]
#[ignore = "opens windows on this desktop"]
fn a_damaged_update_changes_nothing() {
    let folder = TempDir::new().unwrap();
    let program = downloaded(folder.path());
    let before = std::fs::read(&program).unwrap();
    let bo = Desk::open_program(&program, "updates", "bo", SIZE, &[offer(b"something else".to_vec(), &before)]);
    bo.go_by("Bo");
    until("the pop-up is there", || bo.part("update-now").is_some());
    bo.press("update-now");
    until("it says what is wrong", || bo.part("update-problem").is_some_and(|it| it.label.contains("damaged")));
    bo.picture("damaged");
    pause(2500);
    assert!(bo.part("update-problem").is_some(), "it looked again while someone was reading");
    assert!(std::fs::read(&program).unwrap() == before && !program.with_extension("new").exists());
    bo.press("later");
}

#[test]
#[ignore = "opens windows on this desktop"]
fn it_is_installed_from_the_pop_up() {
    let (folder, places) = (TempDir::new().unwrap(), TempDir::new().unwrap());
    let program = downloaded(folder.path());
    let settings = [("EARLYBIRD_TEST_PLACES", places.path().display().to_string())];
    let cy = Desk::open_program(&program, "updates", "cy", SIZE, &settings);
    cy.go_by("Cy");
    until("it asks", || cy.part("install").is_some());
    pause(300);
    cy.picture("install");
    cy.press("install");
    cy.reopened();
    until("Cy is still Cy", || cy.shows("Create a server"));
    pause(900);
    assert!(cy.part("install").is_none(), "it does not ask what is done");
    let installed = places.path().join("Programs/Earlybird/earlybird.exe");
    assert!(
        places.path().join("Desktop/Earlybird.lnk").exists() && places.path().join("Start menu/Earlybird.lnk").exists()
    );
    // The one that runs now is that one: the download can go.
    std::fs::remove_file(&program).unwrap();
    assert!(std::fs::remove_file(&installed).is_err());
    cy.quit_and_free(&installed);
    let key = format!(r"HKCU\Software\EarlybirdTests\{}", places.path().file_name().unwrap().display());
    let listed = std::process::Command::new("reg").args(["query", &key, "/v", "UninstallString"]).output().unwrap();
    assert!(String::from_utf8_lossy(&listed.stdout).contains("--remove"));
    std::process::Command::new("reg").args(["delete", &key, "/f"]).output().unwrap();
}
