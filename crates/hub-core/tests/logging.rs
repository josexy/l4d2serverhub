use hub_core::{
    Hub, create_pool,
    errors::AppError,
    logging,
    models::{AppSettings, LogLevel, LoggingSettings},
    settings_store,
};
use std::fs;

#[tokio::test]
async fn invalid_settings_cannot_enable_startup_logging() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("logs");
    let pool = create_pool("sqlite::memory:").await.unwrap();
    let settings = AppSettings {
        http_timeout_ms: 0,
        logging: LoggingSettings {
            enabled: true,
            ..Default::default()
        },
        ..Default::default()
    };
    sqlx::query("INSERT INTO settings(key, value_json) VALUES ('app', ?)")
        .bind(serde_json::to_string(&settings).unwrap())
        .execute(&pool)
        .await
        .unwrap();
    assert!(matches!(
        Hub::start(pool, Some(vec![]), Some(dir.clone())).await,
        Err(AppError::InvalidSettings(_))
    ));
    assert!(!dir.exists());
}

// The log facade allows one installation per process. Exercise startup and
// subsequent changes on the same writer, as the desktop does.
#[tokio::test]
async fn logs_respect_settings_rotation_redaction_and_clear_scope() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let pool = create_pool("sqlite::memory:").await.unwrap();
    let mut settings = AppSettings::default();
    settings.logging.enabled = true;
    settings_store::save_settings(&pool, &settings)
        .await
        .unwrap();
    let hub = Hub::start(pool, Some(vec![]), Some(dir.to_owned()))
        .await
        .unwrap();
    let state = hub.log_state();
    let current = dir.join("l4d2-server-hub.log");
    log::info!(target:"hub_core", "root target");
    log::debug!(target:"hub_core", "too verbose");
    log::error!(target:"hub_core_other", "unrelated");
    log::logger().flush();
    let startup = fs::read_to_string(&current).unwrap();
    assert!(startup.contains("[INFO][hub_core] no cached startup nonce available"));
    assert!(startup.contains("[INFO][hub_core] root target"));
    assert!(!startup.contains("unrelated") && !startup.contains("too verbose"));
    state.apply_settings(&LoggingSettings::default());
    fs::remove_file(&current).unwrap();
    log::warn!(target:"hub_core","disabled");
    log::warn!(target:"hub_core::test","disabled");
    log::logger().flush();
    assert!(!current.exists());
    state.apply_settings(&LoggingSettings {
        enabled: true,
        level: LogLevel::Warn,
    });
    let key = "B320".repeat(8);
    log::info!(target:"hub_core::test","below threshold");
    log::error!(target:"reqwest::test","dependency {key}");
    log::warn!(target:"hub_core::test","sample {key}");
    log::logger().flush();
    let text = fs::read_to_string(&current).unwrap();
    assert!(text.contains("[redacted]"));
    assert!(!text.contains(&key) && !text.contains("dependency") && !text.contains("threshold"));
    let unrelated = [
        "other.log",
        "l4d2-server-hub-copy.log",
        "l4d2-server-hub_notes.log.bak",
        "l4d2-server-hub_2026-99-99.log",
    ];
    for name in unrelated {
        fs::write(dir.join(name), "keep").unwrap();
    }
    for index in 0..8 {
        fs::OpenOptions::new()
            .write(true)
            .open(&current)
            .unwrap()
            .set_len(5 * 1024 * 1024)
            .unwrap();
        log::warn!(target:"hub_core::test","entry {index}");
        log::logger().flush();
    }
    assert_eq!(fs::read_dir(dir).unwrap().count(), unrelated.len() + 6);
    assert!(fs::read_to_string(&current).unwrap().contains("entry 7"));
    fs::write(
        dir.join("l4d2-server-hub_2026-05-25_10-11-12.log.bak"),
        "old",
    )
    .unwrap();
    assert_eq!(logging::clear_log_files_in_dir(dir).await.unwrap(), 7);
    assert_eq!(fs::metadata(&current).unwrap().len(), 0);
    for name in unrelated {
        assert_eq!(fs::read_to_string(dir.join(name)).unwrap(), "keep");
    }
}
