//! Full messages with values, word order or plurals that depend on the locale.
use super::{Locale, Msg};
use hub_core::SavedList;

impl Locale {
    pub(crate) fn page(self, page: usize, last: usize) -> String {
        match self {
            Self::Zh => format!("第 {page}/{last} 页"),
            Self::En => format!("Page {page} of {last}"),
        }
    }

    pub(crate) fn page_size(self, n: usize) -> String {
        match self {
            Self::Zh => format!("{n} 行"),
            Self::En if n == 1 => "1 row".into(),
            Self::En => format!("{n} rows"),
        }
    }

    pub(crate) fn forget_search(self, value: &str) -> String {
        match self {
            Self::Zh => format!("删除搜索“{value}”"),
            Self::En => format!("Delete search “{value}”"),
        }
    }

    pub(crate) fn last_updated(self, time: &str) -> String {
        match self {
            Self::Zh => format!("最近更新于 {time}"),
            Self::En => format!("Last updated {time}"),
        }
    }

    pub(crate) fn last_joined(self, time: &str) -> String {
        match self {
            Self::Zh => format!("上次连接于 {time}"),
            Self::En => format!("Last joined {time}"),
        }
    }

    pub(crate) fn population(self, players: u32, capacity: u32, bots: u32) -> String {
        match self {
            Self::Zh => format!("{players}/{capacity}（{bots} 个机器人）"),
            Self::En if bots == 1 => format!("{players}/{capacity} (1 bot)"),
            Self::En => format!("{players}/{capacity} ({bots} bots)"),
        }
    }

    pub(crate) fn backup_summary(self, groups: usize, favorites: usize, history: usize) -> String {
        match self {
            Self::Zh => format!(
                "备份中有 {groups} 个分组、{favorites} 条收藏和 {history} 条历史记录。搜索历史和 Steam 密钥会保留。"
            ),
            Self::En => format!(
                "Groups {groups} · Favorites {favorites} · History {history}. Search history and the Steam key will be kept."
            ),
        }
    }

    pub(crate) fn cleared_logs(self, n: u32) -> String {
        match self {
            Self::Zh => format!("已清理 {n} 个日志文件"),
            Self::En if n == 1 => "Cleared one log file".into(),
            Self::En => format!("Cleared {n} log files"),
        }
    }

    pub(crate) fn saved_count(self, n: usize) -> String {
        match self {
            Self::Zh => format!("{n} 条"),
            Self::En => format!("{n} saved"),
        }
    }

    pub(crate) fn records(self, n: usize) -> String {
        match self {
            Self::Zh => format!("{n} 条记录"),
            Self::En if n == 1 => "1 record".into(),
            Self::En => format!("{n} records"),
        }
    }

    pub(crate) fn connections(self, n: u64) -> String {
        match self {
            Self::Zh => format!("{n} 次连接"),
            Self::En if n == 1 => "1 connection".into(),
            Self::En => format!("{n} connections"),
        }
    }

    pub(crate) fn selected(self, n: usize) -> String {
        match self {
            Self::Zh => format!("已选择 {n} 条"),
            Self::En => format!("{n} selected"),
        }
    }

    pub(crate) fn delete_group(self, name: &str, n: usize) -> String {
        match self {
            Self::Zh => format!("将删除「{name}」分组及其中的 {n} 条收藏。其他分组不受影响。"),
            Self::En if n == 1 => {
                format!("Delete “{name}” and its only favorite? Other groups will be kept.")
            }
            Self::En => {
                format!("Delete “{name}” and its {n} favorites? Other groups will be kept.")
            }
        }
    }

    pub(crate) fn delete_records(self, n: usize) -> String {
        match self {
            Self::Zh => format!("将永久删除所选的 {n} 条记录。"),
            Self::En if n == 1 => "Permanently delete the selected record?".into(),
            Self::En => format!("Permanently delete {n} selected records?"),
        }
    }

    pub(crate) fn clear_history(self, n: usize) -> String {
        match self {
            Self::Zh => format!("将永久删除全部 {n} 条连接记录，收藏不受影响。"),
            Self::En if n == 1 => "Delete the only history record? Favorites will be kept.".into(),
            Self::En => format!("Delete all {n} history records? Favorites will be kept."),
        }
    }

    pub(crate) fn move_favorites(self, n: usize) -> String {
        match self {
            Self::Zh => format!("移动所选的 {n} 条收藏"),
            Self::En if n == 1 => "Move the selected favorite".into(),
            Self::En => format!("Move {n} selected favorites"),
        }
    }

    pub(crate) fn rename_group(self, name: &str) -> String {
        match self {
            Self::Zh => format!("重命名「{name}」分组。"),
            Self::En => format!("Rename the “{name}” group."),
        }
    }

    pub(crate) fn recheck_scope(self, fav: bool, total: usize, errors: usize) -> String {
        match (self, fav) {
            (Locale::Zh, true) => {
                format!("复查当前分组全部 {total} 条收藏，含筛选外记录。上次查询失败 {errors} 条。")
            }
            (Locale::Zh, false) => {
                format!("复查全部 {total} 条历史，含筛选外记录。上次查询失败 {errors} 条。")
            }
            (Locale::En, true) if total == 1 => format!(
                "Recheck the only favorite in this group, even if filtered out. {errors} failed last time."
            ),
            (Locale::En, false) if total == 1 => format!(
                "Recheck the only history record, even if filtered out. {errors} failed last time."
            ),
            (Locale::En, true) => format!(
                "Recheck all {total} favorites in this group, including filtered-out entries. {errors} failed last time."
            ),
            (Locale::En, false) => format!(
                "Recheck all {total} history records, including filtered-out entries. {errors} failed last time."
            ),
        }
    }

    pub(crate) fn confirm_cleanup(
        self,
        list: SavedList,
        n: usize,
        checked: usize,
        outside: usize,
        incomplete: usize,
    ) -> String {
        let mut text = match (self, list) {
            (Locale::Zh, SavedList::Favorites) => format!(
                "已复查当前分组全部 {checked} 条收藏。将永久删除其中 {n} 条查询失败的收藏。"
            ),
            (Locale::Zh, SavedList::History) => {
                format!("已复查全部 {checked} 条历史。将永久删除其中 {n} 条查询失败的记录。")
            }
            (Locale::En, SavedList::Favorites) if checked == 1 => {
                "The only favorite in this group failed the recheck. Permanently delete it?".into()
            }
            (Locale::En, SavedList::History) if checked == 1 => {
                "The only history record failed the recheck. Permanently delete it?".into()
            }
            (Locale::En, SavedList::Favorites) => format!(
                "Rechecked this entire group ({checked} favorites). Permanently delete the failed entries ({n})?"
            ),
            (Locale::En, SavedList::History) => format!(
                "Rechecked all {checked} history records. Permanently delete the failed entries ({n})?"
            ),
        };
        if outside > 0 {
            text.push_str(&match self {
                Locale::Zh => format!("待删除项中有 {outside} 条不在当前筛选结果内。"),
                Locale::En if outside == 1 => {
                    " This includes one record outside the current filter.".into()
                }
                Locale::En => {
                    format!(" Of these, {outside} are outside the current filter.")
                }
            });
        }
        if incomplete > 0 {
            text.push_str(&match self {
                Locale::Zh => format!("另有 {incomplete} 条请求未完成，已排除。"),
                Locale::En if incomplete == 1 => " One incomplete query was excluded.".into(),
                Locale::En => format!(" Excluded {incomplete} incomplete queries."),
            });
        }
        if self == Self::En {
            text.push(' ');
        }
        text.push_str(self.tr(Msg::NetworkWarning));
        text
    }

    pub(crate) fn cleanup_summary(
        self,
        total: usize,
        saved: usize,
        skipped: usize,
        errors: usize,
        incomplete: usize,
    ) -> String {
        let result = || match total {
            1 if errors > 0 => "The query failed.".to_owned(),
            1 => "The query succeeded.".to_owned(),
            _ => format!("{errors} of {total} queries failed."),
        };
        if skipped > 0 {
            return match self {
                Locale::Zh => format!(
                    "已查询 {total} 个地址，失败 {errors} 个。已写入 {saved} 条，因数据变更跳过 {skipped} 条，请重新刷新。"
                ),
                Locale::En => format!(
                    "{} Saved {saved} and skipped {skipped} due to changes. Refresh again.",
                    result()
                ),
            };
        }
        if incomplete > 0 {
            return match self {
                Locale::Zh => {
                    format!("有 {incomplete} 条记录无法确认。未删除任何记录，请检查网络后重试。")
                }
                Locale::En if incomplete == 1 => {
                    "Could not verify one record. Nothing was deleted. Check the network and retry."
                        .into()
                }
                Locale::En => format!(
                    "Could not verify {incomplete} records. Nothing was deleted. Check the network and retry."
                ),
            };
        }
        self.tr(Msg::NoFailedEntries).into()
    }
}

#[cfg(test)]
mod tests {
    use super::Locale;

    #[test]
    fn counts_and_names_follow_the_selected_language() {
        assert_eq!(Locale::En.records(1), "1 record");
        assert_eq!(Locale::En.population(4, 8, 1), "4/8 (1 bot)");
        assert_eq!(Locale::En.population(4, 8, 0), "4/8 (0 bots)");
        assert_eq!(Locale::Zh.page_size(50), "50 行");
        assert_eq!(Locale::Zh.page(2, 5), "第 2/5 页");
        assert_eq!(Locale::En.forget_search("{战役}"), "Delete search “{战役}”");
    }
}
