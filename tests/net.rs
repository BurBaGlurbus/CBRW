//! Checks the Crab Game network protocol without Steam: byte layout of the packets and
//! resistance to damaged messages. The expected bytes are written out by hand from the
//! layout of the original `Packet` class, not produced by the code under test.

use bevy::math::{Quat, Vec3};
use fps_controller::net::packet::{
    ClientPacket, Delivery, HostPacket, InboundToHost, LeaveReason, PeerPacket,
};
use fps_controller::net::tables::{self, ModeKind};
use fps_controller::net::wire::{Blob, DecodeError};

const ALICE: u64 = 76_561_198_000_000_001;
const BOB: u64 = 76_561_198_000_000_002;

/// Joins byte groups written as hex, e.g. `"0c000000 0d000000"`.
fn hex(text: &str) -> Vec<u8> {
    let digits: Vec<u8> = text
        .bytes()
        .filter(|b| !b.is_ascii_whitespace())
        .map(|b| (b as char).to_digit(16).expect("hex digit") as u8)
        .collect();
    digits
        .chunks(2)
        .map(|pair| pair[0] << 4 | pair[1])
        .collect()
}

#[test]
fn packets_a_client_sends_have_the_original_bytes() {
    let position = PeerPacket::PlayerPosition {
        position: Vec3::new(1.0, -2.5, 0.0),
    };
    assert_eq!(
        position.encode(),
        hex("10000000 0d000000 0000803f 000020c0 00000000")
    );
    let rotation = PeerPacket::PlayerRotation {
        yaw: 90.0,
        pitch: -10.0,
    };
    assert_eq!(
        rotation.encode(),
        hex("0c000000 0e000000 0000b442 000020c1")
    );
    assert_eq!(PeerPacket::HandShake.encode(), hex("04000000 00000000"));
    assert_eq!(
        ClientPacket::RequestToSpawn {
            streamer_mode: true
        }
        .encode(),
        hex("05000000 0b000000 01")
    );
    assert_eq!(
        ClientPacket::ChatMessage { text: "hi".into() }.encode(),
        hex("0a000000 02000000 02000000 6869")
    );
    assert_eq!(
        ClientPacket::PunchPlayer {
            target: ALICE,
            direction: Vec3::X
        }
        .encode(),
        hex("18000000 1b000000 014c5e0201001001 0000803f 00000000 00000000")
    );
    assert_eq!(
        ClientPacket::SerializedInventory {
            inventory: Blob(vec![1, 2, 3])
        }
        .encode(),
        hex("0b000000 21000000 03000000 010203")
    );
}

#[test]
fn packets_from_a_host_are_read_in_the_original_order() {
    let load_map = hex("0c000000 09000000 06000000 00000000");
    assert_eq!(
        HostPacket::decode(&load_map),
        Ok(HostPacket::LoadMap { map: 6, mode: 0 })
    );
    let spawn = hex(
        "23000000 11000000 014c5e0201001001 0000803f 00000040 00004040 02000000 01 02000000 aabb",
    );
    assert_eq!(
        HostPacket::decode(&spawn),
        Ok(HostPacket::SpawnPlayer {
            player: ALICE,
            position: Vec3::new(1.0, 2.0, 3.0),
            number: 2,
            streamer_mode: true,
            inventory: Blob(vec![0xaa, 0xbb]),
        })
    );
    let ready = hex("1a000000 13000000 02000000 014c5e0201001001 01 024c5e0201001001 00");
    assert_eq!(
        HostPacket::decode(&ready),
        Ok(HostPacket::AllReadyPlayers {
            ready: vec![(ALICE, true), (BOB, false)]
        })
    );
    let chat = hex("1a000000 02000000 014c5e0201001001 03000000 416e6e 03000000 796f21");
    assert_eq!(
        HostPacket::decode(&chat),
        Ok(HostPacket::ChatMessage {
            sender: ALICE,
            name: "Ann".into(),
            text: "yo!".into()
        })
    );
}

/// Body bytes that every packet can read: small counts, finite numbers.
fn random_body(random: &mut fastrand::Rng) -> Vec<u8> {
    let mut body = Vec::new();
    for _ in 0..random.usize(0..24) {
        match random.u8(0..4) {
            0 => body.extend_from_slice(&random.i32(0..4).to_le_bytes()),
            1 => body.extend_from_slice(&(random.f32() * 200.0 - 100.0).to_le_bytes()),
            2 => body.extend_from_slice(&random.u64(..).to_le_bytes()),
            _ => body.push(random.u8(0..2)),
        }
    }
    body.extend_from_slice(&[0; 96]);
    body
}

fn message(id: i32, body: &[u8]) -> Vec<u8> {
    let mut bytes = ((body.len() + 4) as i32).to_le_bytes().to_vec();
    bytes.extend_from_slice(&id.to_le_bytes());
    bytes.extend_from_slice(body);
    bytes
}

/// Reads random bodies for every packet number, writes the result and reads it again.
fn round_trip<T: std::fmt::Debug + PartialEq>(
    all: &[(i32, &'static str)],
    decode: fn(&[u8]) -> Result<T, DecodeError>,
    encode: fn(&T) -> Vec<u8>,
) {
    let mut random = fastrand::Rng::with_seed(1362);
    for &(id, name) in all {
        let mut read = 0;
        for _ in 0..400 {
            let bytes = message(id, &random_body(&mut random));
            let Ok(packet) = decode(&bytes) else { continue };
            read += 1;
            let written = encode(&packet);
            assert_eq!(decode(&written), Ok(packet), "{name}");
            assert!(written.len() <= bytes.len(), "{name}");
            for end in 0..written.len() {
                assert!(decode(&written[..end]).is_err(), "{name} cut at {end}");
            }
        }
        assert!(read > 20, "{name} was read only {read} times");
    }
}

#[test]
fn every_packet_survives_a_round_trip() {
    round_trip(HostPacket::ALL, HostPacket::decode, HostPacket::encode);
    round_trip(
        ClientPacket::ALL,
        ClientPacket::decode,
        ClientPacket::encode,
    );
    round_trip(PeerPacket::ALL, PeerPacket::decode, PeerPacket::encode);
}

#[test]
fn packet_numbers_are_unique_and_complete() {
    let host: Vec<i32> = HostPacket::ALL.iter().map(|(id, _)| *id).collect();
    assert_eq!(host, (1..=78).collect::<Vec<_>>());
    let mut to_host: Vec<i32> = ClientPacket::ALL
        .iter()
        .chain(PeerPacket::ALL)
        .map(|(id, _)| *id)
        .collect();
    to_host.sort_unstable();
    let never_sent = [1, 3, 7, 12, 15, 17, 18, 23];
    let expected: Vec<i32> = (0..=36).filter(|id| !never_sent.contains(id)).collect();
    assert_eq!(to_host, expected);
}

#[test]
fn damaged_messages_are_refused_without_panicking() {
    for too_short in ["", "010000", "04000000", "04000000 0b0000"] {
        let too_short = HostPacket::decode(&hex(too_short));
        assert!(matches!(too_short, Err(DecodeError::TooShort { .. })));
    }
    // Steam already knows how long a message is, so nobody compares that with the header.
    for length in ["04000000", "63000000", "ffffffff"] {
        let packet = HostPacket::decode(&hex(&format!("{length} 0b000000")));
        assert_eq!(packet, Ok(HostPacket::EnterGame));
    }
    assert_eq!(
        HostPacket::decode(&message(79, &[])),
        Err(DecodeError::UnknownPacket(79))
    );
    let huge_list = message(48, &i32::MAX.to_le_bytes());
    assert_eq!(
        HostPacket::decode(&huge_list),
        Err(DecodeError::BadCount(i32::MAX))
    );
    let negative_list = message(48, &(-1i32).to_le_bytes());
    assert_eq!(
        HostPacket::decode(&negative_list),
        Err(DecodeError::BadCount(-1))
    );
    let not_a_number = message(20, &f32::NAN.to_le_bytes());
    assert_eq!(
        HostPacket::decode(&not_a_number),
        Err(DecodeError::BadNumber)
    );

    let mut random = fastrand::Rng::with_seed(7);
    for _ in 0..200_000 {
        let body: Vec<u8> = (0..random.usize(0..64)).map(|_| random.u8(..)).collect();
        let bytes = message(random.i32(-2..82), &body);
        let _ = HostPacket::decode(&bytes);
        let _ = InboundToHost::decode(&bytes);
        let _ = HostPacket::decode(&body);
    }
}

#[test]
fn text_is_ascii_like_the_original() {
    let packet = ClientPacket::ChatMessage {
        text: "h\u{e9}llo \u{1f980}".into(),
    };
    assert_eq!(
        ClientPacket::decode(&packet.encode()),
        Ok(ClientPacket::ChatMessage {
            text: "h?llo ??".into()
        })
    );
}

#[test]
fn movement_is_the_only_repeated_traffic_that_may_get_lost() {
    let unreliable = |packet: &HostPacket| packet.delivery() == Delivery::Unreliable;
    assert!(unreliable(&HostPacket::PlayerPosition {
        player: ALICE,
        position: Vec3::ZERO
    }));
    assert!(unreliable(&HostPacket::PhysicsObject {
        object: 1,
        position: Vec3::ZERO,
        velocity: Vec3::ZERO,
        angular_velocity: Vec3::ZERO,
        rotation: Quat::IDENTITY,
    }));
    assert!(!unreliable(&HostPacket::LoadMap { map: 0, mode: 0 }));
    assert_eq!(PeerPacket::HandShake.delivery(), Delivery::Reliable);
}

#[test]
fn map_and_mode_numbers_name_the_right_scenes() {
    let dorm = tables::net_map(tables::DORM).expect("dorm");
    assert_eq!((dorm.name, dorm.scene), ("Dorm", 2));
    let waiting = tables::net_mode(tables::WAITING_ROOM).expect("waiting room");
    assert_eq!(waiting.kind, ModeKind::Waiting);
    assert_eq!(tables::net_map(62), None);
    assert_eq!(tables::net_map(-1), None);
    for (number, map) in tables::MAPS.iter().enumerate() {
        assert_eq!(
            tables::map_number_of_scene(map.scene),
            Some(number as i32),
            "{}",
            map.name
        );
    }
}

#[test]
fn unknown_codes_are_kept() {
    assert_eq!(LeaveReason::from(2), LeaveReason::Banned);
    assert_eq!(LeaveReason::from(9), LeaveReason::Other(9));
    assert_eq!(i32::from(LeaveReason::Other(9)), 9);
}
