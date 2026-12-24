//! Models and other files travel next to the edits, continue after an interruption and
//! only count once their content was verified.

mod support;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant, SystemTime},
};

use rengine_collab::{
    depot::{DepotError, hex},
    message::{
        Checksum, Event, FILE_WINDOW, FileInfo, FileKind, MAX_FILE, MAX_FILE_COUNT, Request, Role,
    },
    seat::{News, Phase, Ticket},
};
use rengine_core::{EntityUid, Kind, Resource, SceneOp};
use sha2::{Digest, Sha256};
use support::{
    Friend, Network, Outcome, PATIENCE, Party, agree, sample,
    stage::{Stage, live, snapshot},
    visitor::{boss, guest},
    wait,
};

const MIB: usize = 1 << 20;

/// Repeatable content that looks like a compressed file.
fn content(seed: u64, size: usize) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut data = Vec::with_capacity(size + 8);
    while data.len() < size {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        data.extend(x.to_le_bytes());
    }
    data.truncate(size);
    data
}

fn info(data: &[u8]) -> FileInfo {
    FileInfo {
        id: EntityUid::generate(),
        digest: Sha256::digest(data).into(),
        size: data.len() as u64,
        kind: FileKind::Model,
    }
}

fn unfinished(folder: &Path, digest: &Checksum) -> PathBuf {
    folder.join(hex(digest) + ".part")
}

/// Bytes of an unfinished file on disk.
fn saved(folder: &Path, digest: &Checksum) -> u64 {
    fs::metadata(unfinished(folder, digest)).map_or(0, |data| data.len())
}

fn heard(friend: &Friend, news: &News) -> bool {
    friend.news.contains(news)
}

fn times(friend: &Friend, news: &News) -> usize {
    friend.news.iter().filter(|n| *n == news).count()
}

/// Run everybody's frames until something is true, with a closure that remembers things.
fn follow(
    what: &str,
    people: &mut [&mut Friend],
    mut done: impl FnMut(&mut [&mut Friend]) -> Outcome<bool>,
) -> Outcome {
    let end = Instant::now() + PATIENCE;
    while !done(people)? {
        for person in people.iter_mut() {
            person.frame();
        }
        if Instant::now() > end {
            let states = people.iter().map(|p| (p.seat.phase(), p.seat.downloads()));
            let states: Vec<_> = states.collect();
            return Err(format!("waited too long for {what}: {states:?}").into());
        }
        thread::sleep(Duration::from_millis(1));
    }
    Ok(())
}

/// Someone offers a file, and the room has it.
fn deliver(owner: &mut Friend, friend: &mut Friend, info: FileInfo, data: &[u8]) -> Outcome {
    friend.seat.provide(info, Arc::new(data.to_vec()));
    wait("a delivery", &mut [owner, friend], |f| {
        heard(f[0], &News::File(info)) && heard(f[1], &News::Delivered(info))
    })
}

/// Close the room and wait until everybody has heard of it. Before that, "live" still means the old
/// connection, and a request goes down with it.
fn shut(party: &mut Party, people: &mut [&mut Friend]) -> Outcome {
    party.close()?;
    wait("the end of the room", people, |f| {
        f.iter().all(|person| !person.live())
    })
}

/// Someone downloads a file of the room and gets exactly the announced bytes.
fn receive(friend: &mut Friend, info: FileInfo, data: &[u8]) -> Outcome {
    friend.seat.fetch(info);
    wait("a download", &mut [friend], |f| {
        heard(f[0], &News::Ready(info.digest))
    })?;
    assert!(fs::read(friend.folder.join(hex(&info.digest)))? == data);
    assert!(!unfinished(&friend.folder, &info.digest).exists());
    assert_eq!(friend.seat.downloads().files, 0);
    Ok(())
}

/// A friend with a network of their own.
fn join_through(
    party: &Party,
    owner: &mut Friend,
    network: &Network,
    name: &str,
) -> Outcome<Friend> {
    let mut invite = party.invite(owner, Role::Editor, 1)?;
    invite.address.port = network.port;
    let ticket = Ticket::new(invite, name.into()).ok_or("random")?;
    let folder = party.dir.path().join(format!("files of {name}"));
    let mut friend = Friend::enter(ticket, folder)?;
    wait("a friend to enter", &mut [owner, &mut friend], |f| {
        f[1].live()
    })?;
    Ok(friend)
}

#[test]
fn a_large_file_travels_in_the_background_while_edits_stay_quick() -> Outcome {
    let (project, ids) = sample(3)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    let data = content(1, 20 * MIB);
    let info = info(&data);
    let total = info.size;
    deniz.seat.provide(info, Arc::new(data.clone()));
    let (mut up, mut down) = (vec![], vec![]);
    let mut waits = vec![];
    let mut asked = false;
    let began = Instant::now();
    while !heard(&owner, &News::Ready(info.digest)) {
        assert!(began.elapsed() < Duration::from_secs(60), "{up:?} {down:?}");
        // The sender, the receiver and somebody else edit all the time.
        let place = 10. + waits.len() as f32;
        let sent = Instant::now();
        owner.shift(ids[0], place)?;
        deniz.shift(ids[1], place)?;
        ece.shift(ids[2], place)?;
        let mut people = [&mut owner, &mut deniz, &mut ece];
        wait("three edits", &mut people, |people| {
            people.iter().all(|p| {
                let there = |id| {
                    p.object(id)
                        .is_ok_and(|o| o.transform.translation[0] == place)
                };
                ids.iter().all(|id| there(*id))
            })
        })?;
        waits.push(sent.elapsed());
        if deniz.seat.uploads().files == 1 {
            up.push(deniz.seat.uploads().done);
        }
        if heard(&owner, &News::File(info)) && !asked {
            asked = true;
            owner.seat.fetch(info);
        } else if owner.seat.downloads().files == 1 {
            let transfer = owner.seat.downloads();
            assert_eq!(transfer.total, total);
            down.push(transfer.done);
        }
    }
    // One slow moment of a busy computer says nothing about the room.
    waits.sort_unstable();
    let usual = waits[waits.len() / 2];
    for progress in [&up, &down] {
        assert!(progress.is_sorted(), "{progress:?}");
        let between = progress.iter().filter(|done| (1..total).contains(*done));
        assert!(between.count() >= 5, "{progress:?}");
    }
    assert!(usual < Duration::from_secs(1), "an edit took {usual:?}");
    assert!(heard(&deniz, &News::Delivered(info)));
    assert!(fs::read(owner.folder.join(hex(&info.digest)))? == data);
    // Nobody got it without asking.
    assert!(!ece.folder.join(hex(&info.digest)).exists());
    agree(&mut [&mut owner, &mut deniz, &mut ece])?;
    Ok(())
}

#[test]
fn a_download_continues_after_every_interruption() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let data = content(2, 5 * MIB + 77);
    let info = info(&data);
    deliver(&mut deniz, &mut owner, info, &data)?;
    network.slow(2, 0);
    network.chop(100_000);
    deniz.seat.fetch(info);
    let mut before = 0;
    for bytes in [700_001, 900_123, 1_200_000] {
        // The connection breaks in the middle of a window.
        network.break_after(bytes);
        wait("an interruption", &mut [&mut deniz], |f| {
            matches!(f[0].seat.phase(), Phase::Away(_))
        })?;
        let kept = saved(&deniz.folder, &info.digest);
        assert!(kept > before + bytes / 2, "{kept} after {before}");
        assert!(!kept.is_multiple_of(FILE_WINDOW));
        assert!(!deniz.folder.join(hex(&info.digest)).exists());
        assert_eq!(deniz.seat.downloads().files, 1);
        deniz.seat.hurry();
        // From here on the progress never falls behind what was on disk.
        follow("more bytes", &mut [&mut deniz], |f| {
            let done = f[0].seat.downloads().done;
            assert!(done + FILE_WINDOW >= kept || !f[0].live());
            let now = saved(&f[0].folder, &info.digest);
            assert!(now >= kept);
            Ok(now >= kept + FILE_WINDOW)
        })?;
        before = kept;
    }
    let mut lowest = u64::MAX;
    follow("the rest", &mut [&mut deniz], |f| {
        if f[0].seat.downloads().files == 1 {
            lowest = lowest.min(f[0].seat.downloads().done);
        }
        Ok(heard(f[0], &News::Ready(info.digest)))
    })?;
    assert!(lowest >= before);
    assert!(fs::read(deniz.folder.join(hex(&info.digest)))? == data);
    assert_eq!(times(&deniz, &News::Ready(info.digest)), 1);
    Ok(())
}

#[test]
fn an_upload_continues_after_every_interruption() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let data = content(3, 5 * MIB + 13);
    let info = info(&data);
    let files = party.folder().join("files");
    network.slow(2, 0);
    network.chop(100_000);
    deniz.seat.provide(info, Arc::new(data.clone()));
    for bytes in [700_001, 900_123, 1_200_000] {
        let start = saved(&files, &info.digest);
        network.break_after(bytes);
        wait("an interruption", &mut [&mut deniz, &mut owner], |f| {
            let gone = f[1].person("Deniz").is_ok_and(|p| !p.online);
            gone && matches!(f[0].seat.phase(), Phase::Away(_))
        })?;
        let kept = saved(&files, &info.digest);
        assert!(kept > start + bytes / 2, "{kept} after {start}");
        assert!(!kept.is_multiple_of(FILE_WINDOW));
        deniz.seat.hurry();
        follow("more bytes", &mut [&mut deniz, &mut owner], |_| {
            let now = saved(&files, &info.digest);
            assert!(now >= kept);
            Ok(now >= kept + FILE_WINDOW)
        })?;
        // The progress continues from the bytes that the room already has.
        assert!(deniz.seat.uploads().done >= kept);
    }
    wait("the upload", &mut [&mut deniz, &mut owner], |f| {
        heard(f[0], &News::Delivered(info)) && heard(f[1], &News::File(info))
    })?;
    assert_eq!(deniz.seat.uploads().files, 0);
    receive(&mut owner, info, &data)
}

#[test]
fn a_download_continues_when_the_editor_starts_again() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let data = content(4, 4 * MIB + 1);
    let info = info(&data);
    deliver(&mut deniz, &mut owner, info, &data)?;
    network.slow(2, 0);
    network.chop(100_000);
    deniz.seat.fetch(info);
    wait("a part of the file", &mut [&mut deniz], |f| {
        saved(&f[0].folder, &info.digest) > MIB as u64
    })?;
    let (ticket, folder) = deniz.leave();
    let kept = saved(&folder, &info.digest);
    assert!(kept > MIB as u64 && kept < info.size);
    // The editor only keeps the ticket as text.
    let ticket = serde_json::from_str(&serde_json::to_string(&ticket)?)?;
    let mut deniz = Friend::enter(ticket, folder)?;
    wait("Deniz to come back", &mut [&mut deniz], |f| f[0].live())?;
    assert_eq!(deniz.seat.files(), [info]);
    deniz.seat.fetch(info);
    let mut first = 0;
    follow("the first progress", &mut [&mut deniz], |f| {
        first = f[0].seat.downloads().done;
        Ok(first > 0)
    })?;
    assert!(first >= kept, "started again at {first} instead of {kept}");
    receive(&mut deniz, info, &data)?;
    // A finished file needs no network at all the next time.
    network.down(true);
    deniz.seat.fetch(info);
    network.down(false);
    deniz.seat.hurry();
    wait("the file again", &mut [&mut deniz], |f| {
        times(f[0], &News::Ready(info.digest)) == 2
    })
}

#[test]
fn files_offered_or_wanted_without_a_connection_follow_later() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let (theirs, ours) = (content(5, 300_000), content(6, 300_000));
    let (wanted, offered) = (info(&theirs), info(&ours));
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    deliver(&mut deniz, &mut owner, wanted, &theirs)?;
    network.cut();
    // The connection is back before the editor of Deniz draws its next frame.
    let end = Instant::now() + Duration::from_millis(1500);
    follow("the window to continue", &mut [&mut owner], |_| {
        Ok(Instant::now() > end)
    })?;
    deniz.seat.provide(offered, Arc::new(ours.clone()));
    deniz.seat.fetch(wanted);
    wait("both files", &mut [&mut owner, &mut deniz], |f| {
        heard(f[0], &News::File(offered)) && heard(f[1], &News::Ready(wanted.digest))
    })?;
    receive(&mut owner, offered, &ours)
}

#[test]
fn an_uploader_with_other_content_is_refused_and_the_real_file_still_arrives() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut mallory = party.friend(&mut owner, Role::Editor, "Mallory")?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let data = content(7, 700_000);
    let info = info(&data);
    let mut other = data.clone();
    other[699_999] ^= 1;
    let files = party.folder().join("files");
    // One changed bit, more than announced, and sizes that no file may have.
    let lies = [
        (info.size, other),
        (info.size - 5, data.clone()),
        (0, data.clone()),
        (MAX_FILE + 1, data.clone()),
        (u64::MAX, data.clone()),
    ];
    for (n, (size, bytes)) in lies.into_iter().enumerate() {
        let lie = FileInfo { size, ..info };
        mallory.seat.provide(lie, Arc::new(bytes));
        wait("a refusal", &mut [&mut owner, &mut mallory], |f| {
            heard(f[1], &News::NoSpace(lie))
        })?;
        assert_eq!(fs::read_dir(&files)?.count(), 0, "lie {n}");
    }
    assert!(!mallory.news.iter().any(|n| matches!(n, News::Delivered(_))));
    // Less than announced: the room keeps waiting for the rest and shows nobody a file.
    let longer = FileInfo {
        size: info.size + 9,
        ..info
    };
    mallory.seat.provide(longer, Arc::new(data.clone()));
    wait("the bytes", &mut [&mut owner, &mut mallory], |_| {
        saved(&files, &info.digest) == info.size
    })?;
    mallory.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut mallory, &mut deniz])?;
    let news = owner.news.iter().chain(&deniz.news);
    assert!(!news.into_iter().any(|n| matches!(n, News::File(_))));
    assert!(owner.seat.files().is_empty());
    drop(mallory);
    wait("Mallory to leave", &mut [&mut owner], |f| {
        f[0].person("Mallory").is_ok_and(|p| !p.online)
    })?;
    deliver(&mut owner, &mut deniz, info, &data)?;
    receive(&mut owner, info, &data)
}

#[test]
fn wrong_bytes_of_someone_who_left_do_not_spoil_the_file_of_the_next_one() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut mallory = join_through(&party, &mut owner, &network, "Mallory")?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let data = content(8, 3 * MIB);
    let info = info(&data);
    let files = party.folder().join("files");
    network.slow(3, 0);
    network.chop(60_000);
    mallory.seat.provide(info, Arc::new(content(9, 3 * MIB)));
    wait("some bytes", &mut [&mut owner, &mut mallory], |_| {
        saved(&files, &info.digest) > MIB as u64
    })?;
    drop(mallory);
    wait("Mallory to leave", &mut [&mut owner], |f| {
        f[0].person("Mallory").is_ok_and(|p| !p.online)
    })?;
    deniz.seat.provide(info, Arc::new(data.clone()));
    wait("an answer", &mut [&mut owner, &mut deniz], |f| {
        let delivered = heard(f[1], &News::Delivered(info));
        delivered || heard(f[1], &News::NoSpace(info))
    })?;
    assert!(!heard(&deniz, &News::NoSpace(info)));
    receive(&mut owner, info, &data)
}

#[test]
fn a_file_that_changed_on_the_disk_of_the_room_is_not_accepted() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let (bad, good) = (content(10, 900_000), content(11, 400_000));
    let (broken, fine) = (info(&bad), info(&good));
    deliver(&mut deniz, &mut owner, broken, &bad)?;
    deliver(&mut deniz, &mut owner, fine, &good)?;
    let path = party.folder().join("files").join(hex(&broken.digest));
    let mut changed = bad.clone();
    changed[450_000] ^= 0x10;
    fs::write(&path, changed)?;
    deniz.seat.fetch(broken);
    let refusal = News::NotReady(broken.digest, DepotError::Damaged);
    wait("the refusal", &mut [&mut deniz], |f| heard(f[0], &refusal))?;
    assert!(!heard(&deniz, &News::Ready(broken.digest)));
    assert_eq!(fs::read_dir(&deniz.folder)?.count(), 0);
    assert_eq!(deniz.seat.downloads().files, 0);
    // The visit and the other files go on.
    receive(&mut deniz, fine, &good)?;
    owner.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    // A repaired file can be fetched again.
    fs::write(&path, &bad)?;
    receive(&mut deniz, broken, &bad)
}

#[test]
fn a_file_that_became_shorter_on_the_disk_of_the_room_is_reported() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let folder = party.folder().join("files");
    for (n, left) in [Some(500_000), Some(0), None].into_iter().enumerate() {
        let data = content(120 + n as u64, 900_000);
        let info = info(&data);
        deliver(&mut deniz, &mut owner, info, &data)?;
        let path = folder.join(hex(&info.digest));
        match left {
            Some(size) => fs::write(&path, &data[..size])?,
            None => fs::remove_file(&path)?,
        }
        deniz.seat.fetch(info);
        // Waiting forever for the rest would leave a progress bar that never moves again.
        let refusal = News::NotReady(info.digest, DepotError::Missing);
        wait("an answer", &mut [&mut deniz], |f| {
            heard(f[0], &refusal) || heard(f[0], &News::Ready(info.digest))
        })?;
        assert!(!heard(&deniz, &News::Ready(info.digest)), "case {n}");
        assert_eq!(deniz.seat.downloads().files, 0);
        // The room admits that it lost the file, so someone who has it can send it again.
        wait("the new list", &mut [&mut owner, &mut deniz], |f| {
            f.iter().all(|person| !person.seat.files().contains(&info))
        })?;
        owner.news.clear();
        deniz.news.clear();
        deliver(&mut deniz, &mut owner, info, &data)?;
        receive(&mut deniz, info, &data)?;
    }
    Ok(())
}

#[test]
fn a_file_that_got_lost_while_the_room_was_closed_can_be_sent_again() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let mut all = vec![];
    for n in 0..3 {
        let data = content(500 + n, 400_000);
        let info = info(&data);
        deliver(&mut deniz, &mut owner, info, &data)?;
        all.push((info, data));
    }
    shut(&mut party, &mut [&mut owner, &mut deniz])?;
    // Somebody cleaned up by hand, and another file is only half there.
    let folder = party.folder().join("files");
    fs::remove_file(folder.join(hex(&all[0].0.digest)))?;
    fs::write(folder.join(hex(&all[1].0.digest)), &all[1].1[..150_000])?;
    party.reopen()?;
    owner.seat.hurry();
    deniz.seat.hurry();
    wait("both to return", &mut [&mut owner, &mut deniz], |f| {
        f.iter().all(|person| person.live())
    })?;
    // Nobody waits for something that is no longer there.
    for person in [&owner, &deniz] {
        assert_eq!(person.seat.files(), [all[2].0]);
    }
    for (info, data) in &all[..2] {
        owner.news.clear();
        deniz.news.clear();
        deliver(&mut deniz, &mut owner, *info, data)?;
        receive(&mut deniz, *info, data)?;
    }
    receive(&mut deniz, all[2].0, &all[2].1)
}

#[test]
fn a_request_without_sense_gets_an_answer_and_changes_nothing() -> Outcome {
    let (project, _) = sample(1)?;
    let party = Party::open(&project)?;
    let mut boss = boss(&party)?;
    let (mut deniz, _) = guest(&party, &mut boss, Role::Viewer, "Deniz")?;
    let data = content(28, 300_000);
    let info = info(&data);
    let digest = info.digest;
    boss.say(&Request::Offer(info))?;
    for offset in [0, FILE_WINDOW] {
        boss.until("request", |e| *e == Event::Want { digest, offset })?;
        for (offset, packet) in window(&data, offset) {
            boss.send_file(digest, offset, packet.to_vec());
        }
    }
    boss.until("receipt", |e| *e == Event::Stored(info))?;
    for person in [&mut boss, &mut deniz] {
        assert!(person.news()?.contains(&Event::File(info)));
    }
    for (digest, offset) in [
        ([7; 32], 0),
        ([7; 32], u64::MAX),
        (digest, info.size),
        (digest, u64::MAX),
    ] {
        deniz.say(&Request::Fetch { digest, offset })?;
        assert_eq!(deniz.news()?, [Event::Missing(digest)], "{offset}");
        assert_eq!(boss.news()?, []);
    }
    // Bytes that nobody asked for do not get anywhere either.
    boss.send_file(digest, 0, vec![1; 1000]);
    boss.send_file([7; 32], 0, vec![1; 1000]);
    assert_eq!(boss.news()?, []);
    // The file is still there, up to its last byte.
    let offset = info.size - 5;
    deniz.say(&Request::Fetch { digest, offset })?;
    let end = Instant::now() + PATIENCE;
    while !deniz.heard.iter().any(|bytes| *bytes == data[299_995..]) {
        assert!(Instant::now() < end, "no answer");
        deniz.listen()?;
    }
    let stored = party.folder().join("files").join(hex(&digest));
    assert!(fs::read(stored)? == data);
    Ok(())
}

#[test]
fn the_same_content_of_two_people_travels_once_and_counts_for_both() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    let data = content(13, MIB);
    let first = info(&data);
    let second = FileInfo {
        id: EntityUid::generate(),
        ..first
    };
    network.slow(2, 0);
    network.chop(30_000);
    deniz.seat.provide(first, Arc::new(data.clone()));
    wait("the first bytes", &mut [&mut owner, &mut deniz], |f| {
        f[1].seat.uploads().done > 0
    })?;
    ece.seat.provide(second, Arc::new(data.clone()));
    let mut people = [&mut owner, &mut deniz, &mut ece];
    wait("both", &mut people, |f| {
        let both = [first, second].map(News::File);
        // Each of them hears about the identity in their own project.
        both.iter().all(|n| heard(f[0], n))
            && heard(f[1], &News::Delivered(first))
            && heard(f[2], &News::Delivered(second))
    })?;
    assert_eq!(owner.seat.files(), [first, second]);
    receive(&mut owner, second, &data)?;

    // The one who sends leaves in the middle, and the other one takes over.
    let data = content(14, 2 * MIB);
    let first = info(&data);
    let second = FileInfo {
        id: EntityUid::generate(),
        ..first
    };
    let files = party.folder().join("files");
    deniz.seat.provide(first, Arc::new(data.clone()));
    wait("some bytes", &mut [&mut owner, &mut deniz], |_| {
        saved(&files, &first.digest) > 300_000
    })?;
    ece.seat.provide(second, Arc::new(data.clone()));
    // An edit after the offer proves that the room knows about it.
    let mut people = [&mut owner, &mut deniz, &mut ece];
    agree(&mut people)?;
    assert_eq!(ece.seat.uploads().done, 0);
    drop(deniz);
    let kept = saved(&files, &first.digest);
    follow("the rest of Ece", &mut [&mut owner, &mut ece], |f| {
        let done = f[1].seat.uploads().done;
        assert!(done == 0 || done >= kept);
        Ok(heard(f[0], &News::File(second)))
    })?;
    receive(&mut owner, second, &data)
}

#[test]
fn one_person_can_use_the_same_content_twice() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    // The same picture imported under two names has two identities in the project.
    let data = Arc::new(content(15, 600_000));
    let first = info(&data);
    let second = FileInfo {
        id: EntityUid::generate(),
        ..first
    };
    deniz.seat.provide(first, data.clone());
    deniz.seat.provide(second, data.clone());
    assert_eq!(deniz.seat.uploads().files, 1);
    wait("both identities", &mut [&mut owner, &mut deniz], |f| {
        let both = [first, second];
        both.iter()
            .all(|info| heard(f[0], &News::File(*info)) && heard(f[1], &News::Delivered(*info)))
    })?;
    assert_eq!(owner.seat.files().len(), 2);
    assert_eq!(deniz.seat.uploads().files, 0);
    receive(&mut owner, first, &data)
}

#[test]
fn a_viewer_downloads_but_cannot_upload() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut viewer = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let data = content(16, 300_000);
    let own = info(&data);
    viewer.seat.provide(own, Arc::new(data.clone()));
    let shared = content(17, 300_000);
    let file = info(&shared);
    deliver(&mut viewer, &mut owner, file, &shared)?;
    // The room answered this download after it had read the offer.
    receive(&mut viewer, file, &shared)?;
    owner.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut viewer])?;
    assert_eq!(owner.seat.files(), [file]);
    assert_eq!(viewer.seat.uploads().done, 0);
    let stored = fs::read_dir(party.folder().join("files"))?;
    let stored: Vec<_> = stored
        .map(|entry| Ok(entry?.file_name()))
        .collect::<std::io::Result<_>>()?;
    assert_eq!(stored, [hex(&file.digest).as_str()]);
    assert!(viewer.live());
    Ok(())
}

#[test]
fn a_small_file_overtakes_a_large_one() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let (large, small) = (content(18, 4 * MIB), content(19, 600_000));
    let (long, short) = (info(&large), info(&small));
    let arrivals = |friend: &Friend, wanted: fn(&News) -> Option<Checksum>| -> Vec<_> {
        friend.news.iter().filter_map(wanted).collect()
    };
    let in_the_room: fn(&News) -> Option<Checksum> = |news| match news {
        News::File(info) => Some(info.digest),
        _ => None,
    };
    let ready: fn(&News) -> Option<Checksum> = |news| match news {
        News::Ready(digest) => Some(*digest),
        _ => None,
    };
    deniz.seat.provide(long, Arc::new(large.clone()));
    deniz.seat.provide(short, Arc::new(small.clone()));
    assert_eq!(deniz.seat.uploads().total, long.size + short.size);
    // Nothing is left to transfer a moment before the news about the last file arrives.
    wait("both uploads", &mut [&mut owner, &mut deniz], |f| {
        f[1].seat.uploads().files == 0 && arrivals(&*f[0], in_the_room).len() == 2
    })?;
    assert_eq!(arrivals(&owner, in_the_room), [short.digest, long.digest]);
    owner.seat.fetch(long);
    owner.seat.fetch(short);
    assert_eq!(owner.seat.downloads().total, long.size + short.size);
    assert_eq!(owner.seat.downloads().files, 2);
    wait("both downloads", &mut [&mut owner, &mut deniz], |f| {
        f[0].seat.downloads().files == 0 && arrivals(&*f[0], ready).len() == 2
    })?;
    assert_eq!(arrivals(&owner, ready), [short.digest, long.digest]);
    for (info, data) in [(long, large), (short, small)] {
        assert!(fs::read(owner.folder.join(hex(&info.digest)))? == data);
    }
    Ok(())
}

#[test]
fn a_room_without_space_says_so_and_takes_files_again_later() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Editor, "Ece")?;
    // Eight of the largest files are all that fits, even while they are on their way.
    let stub = Arc::new(vec![1_u8; 10]);
    for n in 0..8 {
        let large = FileInfo {
            size: MAX_FILE,
            ..info(&content(100 + n, 16))
        };
        deniz.seat.provide(large, stub.clone());
    }
    let files = party.folder().join("files");
    wait("eight announcements", &mut [&mut deniz], |_| {
        fs::read_dir(&files).is_ok_and(|dir| dir.count() == 8)
    })?;
    let data = content(20, 5000);
    let small = info(&data);
    ece.seat.provide(small, Arc::new(data.clone()));
    wait("the refusal", &mut [&mut owner, &mut ece], |f| {
        heard(f[1], &News::NoSpace(small))
    })?;
    assert_eq!(ece.seat.uploads().files, 0);
    assert!(!files.join(hex(&small.digest)).exists());
    drop(deniz);
    wait("Deniz to leave", &mut [&mut owner], |f| {
        f[0].person("Deniz").is_ok_and(|p| !p.online)
    })?;
    deliver(&mut owner, &mut ece, small, &data)?;
    receive(&mut owner, small, &data)
}

/// Catalog entry for an imported picture.
fn picture(file: &FileInfo, name: &str) -> Resource {
    Resource {
        source: file.id,
        digest: file.digest,
        name: name.into(),
        kind: Kind::Texture,
        scale: 1.,
        z_up: false,
        preserve_tint: false,
        looped: false,
        gain_db: 0,
    }
}

#[test]
fn unused_files_make_room_for_new_ones_and_used_files_stay() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut all = vec![];
    for n in 0..MAX_FILE_COUNT {
        let data = content(200 + n as u64, if n == 0 { 3000 } else { 100 });
        all.push((info(&data), data));
    }
    for (info, data) in &all {
        owner.seat.provide(*info, Arc::new(data.clone()));
    }
    let (kept, used) = all[0].clone();
    let id = EntityUid::generate();
    let value = Some(picture(&kept, "wood.png"));
    owner.edit(SceneOp::Resource { id, value })?;
    wait("a full room", &mut [&mut owner], |f| {
        f[0].settled() && f[0].seat.files().len() == MAX_FILE_COUNT
    })?;
    let mut deniz = party.friend(&mut owner, Role::Viewer, "Deniz")?;
    let data = content(20, 5000);
    let new = info(&data);
    // The edit that uses a file follows after its upload, so new files are safe for a while.
    owner.seat.provide(new, Arc::new(data.clone()));
    wait("the refusal", &mut [&mut owner, &mut deniz], |f| {
        heard(f[0], &News::NoSpace(new))
    })?;
    assert_eq!(owner.seat.files().len(), MAX_FILE_COUNT);

    // Another day. Nobody used the other files in the meantime.
    shut(&mut party, &mut [&mut owner, &mut deniz])?;
    party.reopen()?;
    owner.seat.hurry();
    deniz.seat.hurry();
    wait("both to return", &mut [&mut owner, &mut deniz], |f| {
        f.iter().all(|person| person.live())
    })?;
    owner.seat.provide(new, Arc::new(data.clone()));
    wait("one more file", &mut [&mut owner, &mut deniz], |f| {
        heard(f[0], &News::Delivered(new)) && heard(f[1], &News::File(new))
    })?;
    // Everybody knows what the room really has, whether they were there or not.
    let late = party.friend(&mut owner, Role::Viewer, "Late")?;
    for person in [&owner, &deniz] {
        assert!(heard(person, &News::Files));
        assert_eq!(person.seat.files(), [kept, new]);
    }
    assert_eq!(late.seat.files(), [kept, new]);
    let files = party.folder().join("files");
    assert_eq!(fs::read_dir(files)?.count(), 2);
    receive(&mut deniz, kept, &used)?;
    receive(&mut deniz, new, &data)?;

    // A file that went with the others does not keep anyone waiting.
    let (gone, data) = all[7].clone();
    deniz.seat.fetch(gone);
    let refusal = News::NotReady(gone.digest, DepotError::Missing);
    wait("an answer", &mut [&mut deniz], |f| heard(f[0], &refusal))?;
    assert_eq!(deniz.seat.downloads().files, 0);
    // An undo can bring it back into the project, and then somebody sends it again.
    deliver(&mut deniz, &mut owner, gone, &data)?;
    receive(&mut deniz, gone, &data)
}

#[test]
fn a_file_of_the_catalog_only_accepts_its_own_content() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut mallory = party.friend(&mut owner, Role::Editor, "Mallory")?;
    let source = |data: &[u8], id| FileInfo {
        id,
        kind: FileKind::Source,
        ..info(data)
    };
    let (data, other) = (content(24, 50_000), content(25, 50_000));
    let real = source(&data, EntityUid::generate());
    let id = EntityUid::generate();
    let value = Some(picture(&real, "wood.png"));
    owner.edit(SceneOp::Resource { id, value })?;
    agree(&mut [&mut owner, &mut mallory])?;
    // The project already says what belongs to this identity.
    let fake = source(&other, real.id);
    mallory.seat.provide(fake, Arc::new(other));
    wait("a refusal", &mut [&mut owner, &mut mallory], |f| {
        heard(f[1], &News::NoSpace(fake)) || heard(f[1], &News::Delivered(fake))
    })?;
    assert!(!heard(&mallory, &News::Delivered(fake)));
    assert_eq!(owner.seat.files(), []);
    deliver(&mut mallory, &mut owner, real, &data)?;
    // From now on the room itself knows what belongs to it, and how long the content is.
    let other = content(29, 60_000);
    let longer = FileInfo {
        id: EntityUid::generate(),
        size: real.size + 1,
        ..real
    };
    for (lie, bytes) in [(source(&other, real.id), &other), (longer, &data)] {
        mallory.seat.provide(lie, Arc::new(bytes.clone()));
        wait("another refusal", &mut [&mut owner, &mut mallory], |f| {
            heard(f[1], &News::NoSpace(lie)) || heard(f[1], &News::Delivered(lie))
        })?;
        assert!(!heard(&mallory, &News::Delivered(lie)));
    }
    assert_eq!(mallory.seat.files(), [real]);
    receive(&mut mallory, real, &data)
}

#[test]
fn unfinished_files_of_the_past_do_not_fill_the_disk() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let files = party.folder().join("files");
    // Large files that somebody started to send. The first ones are the oldest.
    let forget = |numbers: std::ops::Range<u8>| -> Outcome {
        for n in numbers {
            let file = fs::File::create(unfinished(&files, &[n; 32]))?;
            file.set_len(MAX_FILE - 1)?;
            let age = Duration::from_secs(3600 * (100 - u64::from(n)));
            file.set_modified(SystemTime::now() - age)?;
        }
        Ok(())
    };
    let left = || -> Vec<u8> {
        let all = 0..20;
        all.filter(|n| unfinished(&files, &[*n; 32]).exists())
            .collect()
    };
    shut(&mut party, &mut [&mut owner])?;
    forget(0..6)?;
    party.reopen()?;
    assert_eq!(left(), [2, 3, 4, 5]);
    owner.seat.hurry();
    wait("the owner to return", &mut [&mut owner], |f| f[0].live())?;

    // The same while the room is open and people come and go.
    let mut mallory = party.friend(&mut owner, Role::Editor, "Mallory")?;
    forget(6..9)?;
    let stub = info(&content(26, 16));
    let large = FileInfo {
        size: MAX_FILE,
        ..stub
    };
    mallory.seat.provide(large, Arc::new(vec![1; 10]));
    wait("the first bytes", &mut [&mut owner, &mut mallory], |_| {
        saved(&files, &large.digest) == 10
    })?;
    drop(mallory);
    wait("Mallory to leave", &mut [&mut owner], |f| {
        f[0].person("Mallory").is_ok_and(|p| !p.online)
    })?;
    wait("the old files to go", &mut [&mut owner], |_| {
        left().len() <= 4
    })?;
    // The newest ones can still be continued.
    assert_eq!(left()[..], [6, 7, 8][..]);
    assert_eq!(saved(&files, &large.digest), 10);
    Ok(())
}

#[test]
fn a_hundred_files_at_once_all_arrive() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut files = vec![];
    for n in 0..100 {
        let data = content(400 + n, 2000 + 10 * n as usize);
        files.push((info(&data), data));
    }
    // One frame, as after the import of a whole folder.
    for (info, data) in &files {
        owner.seat.provide(*info, Arc::new(data.clone()));
    }
    assert_eq!(owner.seat.uploads().files, files.len());
    wait("all uploads", &mut [&mut owner], |f| {
        f[0].seat.uploads().files == 0 && f[0].seat.files().len() == files.len()
    })?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let mut ece = party.friend(&mut owner, Role::Viewer, "Ece")?;
    network.down(true);
    wait("the loss", &mut [&mut deniz], |f| !f[0].live())?;
    for (info, _) in &files {
        deniz.seat.fetch(*info);
        ece.seat.fetch(*info);
    }
    assert_eq!(deniz.seat.downloads().files, files.len());
    network.down(false);
    deniz.seat.hurry();
    let ready = |friend: &Friend| {
        let mut files = files.iter();
        files.all(|(info, _)| times(friend, &News::Ready(info.digest)) == 1)
    };
    wait("all downloads", &mut [&mut deniz, &mut ece], |f| {
        f.iter().all(|friend| ready(friend))
    })?;
    for friend in [&deniz, &ece] {
        assert_eq!(friend.seat.downloads().files, 0);
        for (info, data) in &files {
            assert!(fs::read(friend.folder.join(hex(&info.digest)))? == *data);
        }
    }
    Ok(())
}

/// Bytes in one packet of a file.
const PACKET: usize = 48 << 10;

/// Answer of a room to one request, packet by packet.
fn window(data: &[u8], offset: u64) -> Vec<(u64, &[u8])> {
    let start = offset as usize;
    let end = (start + FILE_WINDOW as usize).min(data.len());
    let packets = data[start..end].chunks(PACKET).enumerate();
    packets
        .map(|(n, packet)| (offset + (n * PACKET) as u64, packet))
        .collect()
}

#[test]
fn a_download_that_starts_twice_does_not_stop_in_the_middle() -> Outcome {
    let dir = tempfile::tempdir()?;
    let (project, _) = sample(1)?;
    let data = content(22, 3 * FILE_WINDOW as usize + 5000);
    let info = info(&data);
    let offset = |request: &Request| match request {
        Request::Fetch { digest, offset } if *digest == info.digest => Some(*offset),
        _ => None,
    };
    // The second start can fall between any two packets of the first window.
    for early in 0..=window(&data, 0).len() {
        let stage = Stage::open()?;
        let mut deniz = stage.friend("Deniz", dir.path().join(early.to_string()))?;
        let mut act = stage.admit()?;
        act.until(&mut deniz, "hello", |r| matches!(r, Request::Hello(_)))?;
        act.say(&stage.welcome(Role::Editor, vec![info]))?;
        act.say(&snapshot(0, &project))?;
        let end = Instant::now() + PATIENCE;
        while !heard(&deniz, &News::Entered) {
            assert!(Instant::now() < end, "no welcome: {:?}", deniz.seat.phase());
            act.frame(&mut deniz)?;
        }
        // The editor misses the file as soon as it hears about it. The room has not told
        // everything yet, and a client may wait for that or not.
        deniz.seat.fetch(info);
        act.listen(&mut deniz, Duration::from_millis(100))?;
        let asked = act.unread().iter().find_map(offset);
        if asked.is_none() {
            act.say(&live(0, &project))?;
            act.until(&mut deniz, "request", |r| offset(r) == Some(0))?;
        }
        let first = window(&data, 0);
        for (at, packet) in &first[..early] {
            act.send_file(info.digest, *at, packet);
        }
        if asked.is_some() {
            act.say(&live(0, &project))?;
        }
        deniz.seat.fetch(info);
        act.listen(&mut deniz, Duration::from_millis(30))?;
        for (at, packet) in &first[early..] {
            act.send_file(info.digest, *at, packet);
        }
        let end = Instant::now() + PATIENCE;
        while !heard(&deniz, &News::Ready(info.digest)) {
            let progress = deniz.seat.downloads();
            assert!(Instant::now() < end, "stuck after {early}: {progress:?}");
            act.frame(&mut deniz)?;
            for at in act.unread().iter().filter_map(offset) {
                for (at, packet) in window(&data, at) {
                    act.send_file(info.digest, at, packet);
                }
            }
        }
        assert!(fs::read(deniz.folder.join(hex(&info.digest)))? == data);
        assert_eq!(deniz.seat.downloads().files, 0);
    }
    Ok(())
}

#[test]
fn a_file_wanted_from_the_first_moment_follows_a_large_project() -> Outcome {
    let (project, _) = sample(1500)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let data = content(23, 2 * MIB + 300_000);
    let info = info(&data);
    owner.seat.provide(info, Arc::new(data.clone()));
    wait("the upload", &mut [&mut owner], |f| {
        heard(f[0], &News::Delivered(info))
    })?;
    for (n, piece) in [0, 7_000, 60_000, 150_000].into_iter().enumerate() {
        let network = Network::to(party.address.port)?;
        network.slow(1, 2);
        network.chop(piece);
        let mut invite = party.invite(&mut owner, Role::Viewer, 1)?;
        invite.address.port = network.port;
        let ticket = Ticket::new(invite, format!("Friend {n}")).ok_or("random")?;
        let folder = party.dir.path().join(format!("files {n}"));
        let mut friend = Friend::enter(ticket, folder)?;
        follow("the file", &mut [&mut owner, &mut friend], |f| {
            let ready = heard(f[1], &News::Ready(info.digest));
            if heard(f[1], &News::Entered) && !ready {
                // The editor asks in every frame for everything that it cannot draw.
                f[1].seat.fetch(info);
            }
            Ok(ready)
        })?;
        assert!(fs::read(friend.folder.join(hex(&info.digest)))? == data);
        assert!(friend.project.same_content(&project));
    }
    Ok(())
}

/// Keep everybody else from writing to a file, as some virus scanners and backup programs
/// do. Only Windows enforces this lock.
#[cfg(windows)]
fn seize(path: &Path) -> Outcome<fs::File> {
    let file = fs::OpenOptions::new().read(true).write(true).open(path)?;
    file.lock()?;
    Ok(file)
}

#[cfg(windows)]
#[test]
fn a_disk_error_in_the_middle_of_a_file_does_not_spoil_it() -> Outcome {
    let (project, _) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let network = Network::to(party.address.port)?;
    let mut deniz = join_through(&party, &mut owner, &network, "Deniz")?;
    let data = content(27, 3 * MIB);
    let info = info(&data);
    network.slow(3, 0);
    network.chop(60_000);
    deniz.seat.provide(info, Arc::new(data.clone()));
    let part = unfinished(&party.folder().join("files"), &info.digest);
    let some = |path: &Path| fs::metadata(path).is_ok_and(|data| data.len() > MIB as u64);
    wait("some bytes", &mut [&mut owner, &mut deniz], |_| some(&part))?;
    let seized = seize(&part)?;
    wait("the room to refuse", &mut [&mut owner, &mut deniz], |f| {
        heard(f[1], &News::NoSpace(info))
    })?;
    drop(seized);
    deliver(&mut owner, &mut deniz, info, &data)?;

    // The same on the computer of a friend.
    let part = unfinished(&deniz.folder, &info.digest);
    deniz.seat.fetch(info);
    wait("some bytes", &mut [&mut deniz], |_| some(&part))?;
    let seized = seize(&part)?;
    let refusal = News::NotReady(info.digest, DepotError::Disk);
    wait("the refusal", &mut [&mut deniz], |f| heard(f[0], &refusal))?;
    drop(seized);
    receive(&mut deniz, info, &data)?;
    receive(&mut owner, info, &data)
}

#[test]
fn a_disk_that_refuses_a_file_is_reported_and_can_be_tried_again() -> Outcome {
    let (project, ids) = sample(1)?;
    let mut party = Party::open(&project)?;
    let mut owner = party.owner()?;
    let mut deniz = party.friend(&mut owner, Role::Editor, "Deniz")?;
    let data = content(21, 300_000);
    let info = info(&data);
    // A folder in place of the file refuses every byte, like a full disk.
    let files = party.folder().join("files");
    let obstacle = unfinished(&files, &info.digest);
    fs::create_dir(&obstacle)?;
    deniz.seat.provide(info, Arc::new(data.clone()));
    wait("the room to refuse", &mut [&mut owner, &mut deniz], |f| {
        heard(f[1], &News::NoSpace(info))
    })?;
    fs::remove_dir(&obstacle)?;
    deliver(&mut owner, &mut deniz, info, &data)?;

    let obstacle = unfinished(&owner.folder, &info.digest);
    fs::create_dir(&obstacle)?;
    owner.seat.fetch(info);
    let refusal = News::NotReady(info.digest, DepotError::Disk);
    wait("the refusal", &mut [&mut owner], |f| heard(f[0], &refusal))?;
    assert_eq!(owner.seat.downloads().files, 0);
    deniz.paint(ids[0], [1., 0., 0.])?;
    agree(&mut [&mut owner, &mut deniz])?;
    fs::remove_dir(&obstacle)?;
    receive(&mut owner, info, &data)
}
