use crate::models::LanguagePreference;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Locale {
    Zh,
    En,
}

impl Locale {
    pub(crate) fn date_time(self, date: chrono::DateTime<chrono::Utc>) -> String {
        date.with_timezone(&chrono::Local)
            .format(self.tr("%Y年%-m月%-d日 %H:%M", "%b %-d, %Y, %-I:%M %p"))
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
            DataInUse => self.tr(
                "无法取得应用锁。如果 Server Hub 正在运行，请从系统托盘退出后重试。",
                "Could not acquire the application lock. If Server Hub is running, quit it from the system tray and try again.",
            ),
            SavedDataChanged => self.tr(
                "记录已变更，请核对最新内容后重试。",
                "Records changed. Review the latest entries and try again.",
            ),
            NetworkTimeout => self.tr("查询超时，请重试。", "The query timed out. Try again."),
            SteamKeyMissing => self.tr(
                "请先在设置中填写 Steam Web API Key。",
                "Add your Steam Web API key in Settings.",
            ),
            SteamKeyRejected => self.tr(
                "Steam 拒绝了密钥，请检查后重试。",
                "Steam rejected the key. Check it and try again.",
            ),
            SteamKeyUnavailable => self.tr(
                "无法访问系统凭据库，请解锁后重试。",
                "Could not access the credential store. Unlock it and try again.",
            ),
            KeySavedSettingsFailed => self.tr(
                "密钥已更新，但设置未保存。请重新保存设置。",
                "The key was updated. Save your settings again.",
            ),
            SteamRateLimited => self.tr(
                "Steam 请求过于频繁，请稍后重试。",
                "Steam rate limit reached. Try again later.",
            ),
            SteamUnavailable => self.tr(
                "无法访问 Steam，请检查网络和代理。",
                "Could not reach Steam. Check the network and proxy.",
            ),
            StaleUpstreamNonce(_) => self.tr(
                "第三方验证已过期，请重新刷新。",
                "The server list session expired. Refresh again.",
            ),
            UpstreamUnavailable(_) => self.tr(
                "服务器未返回有效数据，请检查网络后重试。",
                "No valid response. Check the network and retry.",
            ),
            InvalidAddress(_) => self.tr(
                "地址或快照不匹配，请检查主机和游戏端口。",
                "Invalid or mismatched address. Check the host and game port.",
            ),
            LaunchFailed(_) => self.tr(
                "无法启动 Steam，请检查安装和协议关联。",
                "Could not start Steam. Check the installation and protocol handler.",
            ),
            DatabaseMissing => self.tr(
                "主数据库缺失。请保留现有文件，恢复 l4d2-server-hub.sqlite 后重启。",
                "Database missing. Keep the remaining files and restore l4d2-server-hub.sqlite before restarting.",
            ),
            Database(_) => self.tr(
                "本地数据库操作失败，请检查文件和访问权限。",
                "Could not access the local database. Check the file and permissions.",
            ),
            ImportInvalid(_) => self.tr(
                "备份格式或内容无效，请检查文件。",
                "Invalid backup. Check its format and contents.",
            ),
            InvalidSettings(_) => self.tr(
                "设置或筛选规则无效，请检查后重试。",
                "Check the settings and filter rules.",
            ),
            ExportFailed(_) => self.tr(
                "无法保存备份，请检查路径和写入权限。",
                "Could not save the backup. Check the folder and write permissions.",
            ),
            LogOperationFailed(_) => {
                self.tr("无法访问日志文件。", "Could not access the log files.")
            }
            Unexpected(_) => self.tr(
                "操作未完成，请重试。",
                "Could not complete the operation. Try again.",
            ),
        }
    }

    pub(crate) fn tr(self, zh: &'static str, en: &'static str) -> &'static str {
        match self {
            Self::Zh => zh,
            Self::En => en,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TrayLabels {
    pub(crate) open_main: &'static str,
    pub(crate) quit: &'static str,
}

pub(crate) fn tray_labels(language: &LanguagePreference) -> TrayLabels {
    match Locale::from_preference(language) {
        Locale::En => TrayLabels {
            open_main: "Open Main Window",
            quit: "Quit",
        },
        Locale::Zh => TrayLabels {
            open_main: "打开主界面",
            quit: "退出",
        },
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
            tray_labels(&LanguagePreference::En),
            TrayLabels {
                open_main: "Open Main Window",
                quit: "Quit",
            }
        );
    }

    #[test]
    fn tray_labels_use_explicit_chinese() {
        assert_eq!(
            tray_labels(&LanguagePreference::ZhCn),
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
