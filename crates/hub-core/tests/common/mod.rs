use chrono::Utc;
use hub_core::models::{
    Favorite, FavoriteGroup, HistoryRecord, ServerSnapshot, ServerSnapshotInput,
};

pub fn legacy_settings() -> [serde_json::Value; 2] {
    let v100 = serde_json::json!({
        "queryTimeoutMs": 4500, "a2sTimeoutMs": 750, "serverDetailsQueryMode": "http",
        "theme": "light", "language": "zh-CN",
        "httpProxy": {"mode": "system", "customUrl": ""},
        "serverBrowser": {
            "filters": {
                "query": "coop", "showOnline": true, "showEmpty": false,
                "showOfficial": true, "showThird": true, "modeSelections": ["coop"],
                "customRules": {
                    "priority": "blacklist", "whitelist": {"ip": "", "text": ""},
                    "blacklist": {"ip": "", "text": ""}
                }
            },
            "sort": "playersDesc", "pageSize": 25
        },
        "logging": {"enabled": true, "level": "debug"}
    });
    let mut v105 = v100.clone();
    v105["httpTimeoutMs"] = v105
        .as_object_mut()
        .unwrap()
        .remove("queryTimeoutMs")
        .unwrap();
    v105["serverDetailsDisplayMode"] = "window".into();
    [v100, v105]
}

pub fn valid_snapshot() -> ServerSnapshot {
    ServerSnapshot::try_new(ServerSnapshotInput {
        server_id: Some("server-test".to_string()),
        address: "127.0.0.1:27015".to_string(),
        ip: "127.0.0.1".to_string(),
        port: 27015,
        name: "Test Server".to_string(),
        map: "c1m1_hotel".to_string(),
        mode_tags: vec!["coop".to_string()],
        game_description: Some("Left 4 Dead 2".to_string()),
        server_type: Some("Dedicated".to_string()),
        environment: Some("Linux".to_string()),
        version: Some("2.2.4.3".to_string()),
        players: 4,
        max_players: 8,
        bots: 0,
        ping_ms: Some(42),
        vac_secured: true,
        last_seen_at: Utc::now(),
        last_query_error: None,
    })
    .unwrap()
}

pub fn default_group() -> FavoriteGroup {
    let now = Utc::now();
    FavoriteGroup {
        id: "default".to_string(),
        name: "Default".to_string(),
        created_at: now,
        updated_at: now,
    }
}

pub fn favorite(id: &str, address: &str, group_id: &str) -> Favorite {
    let now = Utc::now();
    Favorite {
        id: id.to_string(),
        address: address.to_string(),
        server_id: Some("server-test".to_string()),
        group_id: group_id.to_string(),
        #[expect(deprecated, reason = "Exercise JSON v1 backups with a legacy name")]
        custom_name: Some("Imported favorite".to_string()),
        notes: "Imported notes".to_string(),
        tags: vec!["coop".to_string(), "friends".to_string()],
        created_at: now,
        updated_at: now,
        last_connected_at: Some(now),
        last_snapshot: hub_core::steam_launcher::parse_server_address(address)
            .ok()
            .map(|parts| ServerSnapshot {
                address: parts.as_string(),
                ip: parts.ip,
                port: parts.port,
                ..valid_snapshot()
            }),
    }
}

pub fn history_record(id: &str) -> HistoryRecord {
    let snapshot = valid_snapshot();
    HistoryRecord {
        id: id.to_string(),
        address: snapshot.address.clone(),
        server_id: snapshot.server_id.clone(),
        server_name: snapshot.name.clone(),
        map: snapshot.map.clone(),
        players: snapshot.players,
        max_players: snapshot.max_players,
        connected_at: Utc::now(),
        connection_count: 1,
        last_snapshot: Some(snapshot),
    }
}
