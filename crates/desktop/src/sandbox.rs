//! Offline inputs for the production browser. No user files, credentials or game dispatch.
use crate::models::{
    ServerDetails, ServerPlayer, ServerSnapshot, ServerSnapshotInput, format_player_duration,
};
use chrono::Utc;

pub(crate) fn sample(ix: usize) -> ServerSnapshot {
    let (name, map, mode) = [
        ("周末开黑 · 多人战役", "c2m1_highway", "coop"),
        ("一起生还 · 多人合作", "c3m2_swamp", "coop"),
        ("竞技之夜 · 轮换", "c2m2_fairgrounds", "versus"),
        ("Survival · Rooftop", "c8m5_rooftop", "survival"),
        ("黎明之前 · 写实模式", "c8m1_apartment", "realism"),
        ("油桶争夺 · 清道夫", "c1m4_atrium", "scavenge"),
        (
            "城镇 · 新手友好 · 长名称测试 Long server title for overflow and tooltip checks",
            "c1m1_hotel",
            "coop",
        ),
        ("Safe House", "c11m1_greenhouse", "unknown"),
    ][ix % 8];
    let ip = "127.0.0.1";
    let port = 27015 + ix as u16;
    ServerSnapshot::try_new(ServerSnapshotInput {
        server_id: Some(format!("sample-{ix}")),
        address: format!("{ip}:{port}"),
        ip: ip.into(),
        port,
        name: format!("{name} #{:02}", ix + 1),
        map: map.into(),
        mode_tags: vec![mode.into()],
        game_description: Some("Left 4 Dead 2".into()),
        server_type: Some("Dedicated".into()),
        environment: Some("Linux".into()),
        version: Some("2.2.4.5".into()),
        players: (ix * 5 % 9) as u32,
        max_players: 8,
        bots: (ix % 3) as u32,
        ping_ms: (ix % 7 != 6).then_some((24 + ix * 23 % 217) as u32),
        vac_secured: !ix.is_multiple_of(4),
        last_seen_at: Utc::now(),
        last_query_error: (ix % 18 == 11).then(|| "Timeout".into()),
    })
    .expect("valid offline server")
}

pub(crate) fn rows(count: usize) -> Vec<ServerDetails> {
    (0..count.min(35_000))
        .map(|ix| {
            let mut snapshot = sample(ix);
            if ix.is_multiple_of(11) {
                snapshot.query_port = std::num::NonZeroU16::new(snapshot.port + 1);
            }
            let players = (0..snapshot.players)
                .map(|number| {
                    let seconds = (ix % 100 * 60 + number as usize * 103) as f32;
                    ServerPlayer {
                        name: format!(
                            "{} · {}",
                            [
                                "Rivers", "北辰", "Ada", "Luna", "Lee", "天际", "Cloud", "安然"
                            ][number as usize],
                            number + 1
                        ),
                        score: 136 - 20 * number as i32,
                        duration_sec: seconds,
                        duration_formatted: format_player_duration(seconds as f64),
                    }
                })
                .collect();
            ServerDetails { snapshot, players }
        })
        .collect()
}
