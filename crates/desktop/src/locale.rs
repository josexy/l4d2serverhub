//! UI language is resolved once per session preference change. Views and the
//! native tray use the same locale. Neither translation nor display order is
//! persisted in place of a domain value.
mod format;
mod messages;
use crate::models::LanguagePreference;
pub(crate) use messages::Msg;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locale {
    Zh,
    En,
}

impl Locale {
    pub(crate) fn date_time(self, date: chrono::DateTime<chrono::Utc>) -> String {
        date.with_timezone(&chrono::Local)
            .format(self.tr(Msg::DateTimeFormat))
            .to_string()
    }

    pub(crate) fn from_preference(value: &LanguagePreference) -> Self {
        match value {
            LanguagePreference::ZhCn => Self::Zh,
            LanguagePreference::En => Self::En,
            LanguagePreference::System
                if sys_locale::get_locale()
                    .or_else(system_locale_from_environment)
                    .is_some_and(|s| is_chinese_locale(&s)) =>
            {
                Self::Zh
            }
            LanguagePreference::System => Self::En,
        }
    }

    pub(crate) fn error(self, error: &hub_core::errors::AppError) -> &'static str {
        use hub_core::errors::AppError::*;
        match error {
            DataInUse => self.tr(Msg::DataInUse),
            SavedDataChanged => self.tr(Msg::SavedDataChanged),
            NetworkTimeout => self.tr(Msg::NetworkTimeout),
            SteamKeyMissing => self.tr(Msg::SteamKeyMissing),
            SteamKeyRejected => self.tr(Msg::SteamKeyRejected),
            SteamKeyUnavailable => self.tr(Msg::SteamKeyUnavailable),
            KeySavedSettingsFailed => self.tr(Msg::KeySavedSettingsFailed),
            SteamRateLimited => self.tr(Msg::SteamRateLimited),
            SteamUnavailable => self.tr(Msg::SteamUnavailable),
            StaleUpstreamNonce(_) => self.tr(Msg::ServerSessionExpired),
            UpstreamUnavailable(_) => self.tr(Msg::InvalidResponse),
            InvalidAddress(_) => self.tr(Msg::InvalidAddress),
            LaunchFailed(_) => self.tr(Msg::LaunchFailed),
            DatabaseMissing => self.tr(Msg::DatabaseMissing),
            Database(_) => self.tr(Msg::DatabaseError),
            ImportInvalid(_) => self.tr(Msg::InvalidBackup),
            InvalidSettings(_) => self.tr(Msg::InvalidSettings),
            ExportFailed(_) => self.tr(Msg::ExportFailed),
            LogOperationFailed(_) => self.tr(Msg::LogUnavailable),
            Unexpected(_) => self.tr(Msg::UnexpectedError),
        }
    }

    pub(crate) fn kit_locale(self) -> &'static str {
        match self {
            Self::Zh => "zh-CN",
            Self::En => "en",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrayLabels {
    pub(crate) open_main: &'static str,
    pub(crate) quit: &'static str,
}

pub(crate) fn tray_labels(locale: Locale) -> TrayLabels {
    TrayLabels {
        open_main: locale.tr(Msg::OpenMainWindow),
        quit: locale.tr(Msg::Quit),
    }
}

fn system_locale_from_environment() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .into_iter()
        .find_map(|key| {
            std::env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
}

fn is_chinese_locale(locale: &str) -> bool {
    let normalized = locale.trim().to_ascii_lowercase().replace('_', "-");
    normalized == "zh" || normalized.starts_with("zh-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_labels_use_explicit_english() {
        assert_eq!(
            tray_labels(Locale::En),
            TrayLabels {
                open_main: "Open Main Window",
                quit: "Quit",
            }
        );
    }

    #[test]
    fn tray_labels_use_explicit_chinese() {
        assert_eq!(
            tray_labels(Locale::Zh),
            TrayLabels {
                open_main: "\u{6253}\u{5f00}\u{4e3b}\u{754c}\u{9762}",
                quit: "\u{9000}\u{51fa}",
            }
        );
    }

    #[test]
    fn chinese_locale_detection_accepts_common_windows_locale_names() {
        assert!(is_chinese_locale("zh-CN"));
        assert!(is_chinese_locale("zh_Hans_CN"));
        assert!(is_chinese_locale("ZH-cn"));
        assert!(!is_chinese_locale("en-US"));
    }
}
