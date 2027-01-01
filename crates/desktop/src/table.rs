//! Data shared by the public, favorite and history server tables.
use crate::{
    locale::{Locale, Msg},
    models::ServerSnapshot,
};
use chrono::{DateTime, Utc};
use gpui_kit::assets::IconName;
use icu_collator::{
    Collator, CollatorBorrowed, CollatorPreferences,
    options::{CollatorOptions, Strength},
    preferences::CollationNumericOrdering,
};
use std::{cmp::Ordering, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Field {
    Name,
    Address,
    Map,
    Players,
    Ping,
    Tags,
    Connected,
    Count,
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Sort(Option<(Field, bool)>);

impl Sort {
    pub(crate) fn field(self) -> Option<Field> {
        self.0.map(|(field, _)| field)
    }

    pub(crate) fn toggle(&mut self, field: Field) {
        self.0 = match self.0 {
            Some((old, true)) if old == field => Some((field, false)),
            Some((old, false)) if old == field => None,
            _ => Some((field, true)),
        };
    }

    pub(crate) fn icon(&self, field: Field) -> IconName {
        match self.0 {
            Some((col, true)) if col == field => IconName::SortAscending,
            Some((col, false)) if col == field => IconName::SortDescending,
            _ => IconName::ArrowUpDown,
        }
    }

    pub(crate) fn order(self, rows: &[ServerSnapshot], l: Locale) -> Vec<usize> {
        let mut order: Vec<_> = (0..rows.len()).collect();
        if self.field().is_some() {
            order.sort_by(|&a, &b| self.compare((&rows[a]).into(), (&rows[b]).into(), l));
        }
        order
    }

    /// Compare the same displayed fields whether sorting public indices or saved records.
    pub(crate) fn compare(self, a: ServerRow<'_>, b: ServerRow<'_>, l: Locale) -> Ordering {
        let Some((field, asc)) = self.0 else {
            return Ordering::Equal;
        };
        let text = |a: &str, b: &str| {
            compare(
                (!a.trim().is_empty()).then_some(a),
                (!b.trim().is_empty()).then_some(b),
                asc,
                |a, b| COLLATOR.compare(a, b),
            )
        };
        match field {
            Field::Name => text(a.name, b.name),
            Field::Address => text(a.address, b.address),
            Field::Map => text(a.map, b.map),
            Field::Tags => text(mode_label(a.mode(), l), mode_label(b.mode(), l)),
            Field::Players => compare(
                a.players.map(|p| p.0),
                b.players.map(|p| p.0),
                asc,
                Ord::cmp,
            ),
            Field::Ping => compare(a.ping(), b.ping(), asc, Ord::cmp),
            Field::Connected => compare(a.connected, b.connected, asc, Ord::cmp),
            Field::Count => compare(Some(a.count), Some(b.count), asc, Ord::cmp),
        }
    }
}

/// Borrow display values from a row, including fallbacks for records without a snapshot.
/// The stable key is an address for public rows and a record ID for saved rows.
#[derive(Clone, Copy)]
#[non_exhaustive]
pub(crate) struct ServerRow<'a> {
    pub(crate) id: &'a str,
    pub(crate) name: &'a str,
    pub(crate) custom_name: Option<&'a str>,
    pub(crate) address: &'a str,
    pub(crate) snapshot: Option<&'a ServerSnapshot>,
    pub(crate) map: &'a str,
    pub(crate) players: Option<(u32, u32)>,
    pub(crate) tags: &'a [String],
    pub(crate) notes: &'a str,
    pub(crate) count: u64,
    pub(crate) connected: Option<DateTime<Utc>>,
}

impl<'a> From<&'a ServerSnapshot> for ServerRow<'a> {
    fn from(row: &'a ServerSnapshot) -> Self {
        Self {
            id: &row.address,
            name: &row.name,
            custom_name: None,
            address: &row.address,
            snapshot: Some(row),
            map: &row.map,
            players: Some((row.players, row.max_players)),
            tags: &[],
            notes: "",
            count: 0,
            connected: None,
        }
    }
}

impl ServerRow<'_> {
    pub(crate) fn mode(self) -> &'static str {
        primary_mode(self.snapshot, self.tags)
    }

    pub(crate) fn ping(self) -> Option<u32> {
        self.snapshot.and_then(|s| s.ping_ms)
    }
}

static COLLATOR: LazyLock<CollatorBorrowed<'static>> = LazyLock::new(|| {
    let mut prefs = CollatorPreferences::default();
    prefs.numeric_ordering = Some(CollationNumericOrdering::True);
    let mut options = CollatorOptions::default();
    options.strength = Some(Strength::Primary);
    Collator::try_new(prefs, options).expect("built-in Unicode collation data")
});

fn compare<T>(a: Option<T>, b: Option<T>, asc: bool, cmp: impl Fn(&T, &T) -> Ordering) -> Ordering {
    match (a, b) {
        (Some(a), Some(b)) if asc => cmp(&a, &b),
        (Some(a), Some(b)) => cmp(&b, &a),
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        _ => Ordering::Equal,
    }
}

pub(crate) const MODES: [&str; 6] = [
    "versus", "realism", "coop", "survival", "scavenge", "unknown",
];

pub(crate) fn mode_label(mode: &str, l: Locale) -> &'static str {
    match mode {
        "versus" => l.tr(Msg::Versus),
        "realism" => l.tr(Msg::Realism),
        "coop" => l.tr(Msg::Coop),
        "survival" => l.tr(Msg::Survival),
        "scavenge" => l.tr(Msg::Scavenge),
        _ => l.tr(Msg::Unknown),
    }
}

/// Use the live mode first. Older favorites may also carry arbitrary server
/// keywords alongside a saved mode, so only match exact, known mode names.
pub(crate) fn primary_mode(row: Option<&ServerSnapshot>, saved: &[String]) -> &'static str {
    let known = |tags: &[String]| {
        MODES.into_iter().find(|&mode| {
            mode != "unknown" && tags.iter().any(|t| t.trim().eq_ignore_ascii_case(mode))
        })
    };
    row.and_then(|s| known(&s.mode_tags))
        .or_else(|| known(saved))
        .unwrap_or("unknown")
}

pub(crate) fn snapshot_error(row: &ServerSnapshot, l: Locale) -> Option<String> {
    let reason = hub_core::errors::query_error_summary(row.last_query_error.as_deref()?);
    let label = l.tr(Msg::QueryFailed);
    Some(if reason.is_empty() {
        label.to_owned()
    } else {
        format!("{label} · {reason}")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sandbox::sample;

    #[test]
    fn status_error_is_single_line_redacted_and_bounded() {
        let mut row = sample(0);
        assert!(snapshot_error(&row, Locale::En).is_none());
        row.last_query_error = Some(format!(
            "A2S timeout\r\n{} https://user:pass@localhost/k {}",
            "fA11".repeat(8),
            "超".repeat(200)
        ));
        let text = snapshot_error(&row, Locale::En).unwrap();
        assert!(text.starts_with("Query failed · A2S timeout"));
        assert!(!text.contains(['\r', '\n']));
        assert!(!text.contains("fA11") && !text.contains("pass"));
        assert!(text.ends_with('…'));
        assert!(text.chars().count() <= 160 + "Query failed · ".chars().count());
        row.last_query_error = Some("HTTP 403 token=private".into());
        assert_eq!(
            snapshot_error(&row, Locale::Zh).unwrap(),
            "查询失败 · HTTP 403 [redacted]"
        );
    }

    #[test]
    fn one_localized_mode_uses_display_priority_then_falls_back_to_saved_tags() {
        let mut row = sample(0);
        row.mode_tags = vec![
            "COOP".into(),
            "versus".into(),
            "coop".into(),
            "custom".into(),
        ];
        let saved = vec!["gravity".into(), " COOP ".into(), "secure".into()];
        assert_eq!(
            mode_label(primary_mode(Some(&row), &saved), Locale::Zh),
            "对抗"
        );
        row.mode_tags = vec![
            "unknown".into(),
            "increased_maxplayers".into(),
            "!buy".into(),
        ];
        assert_eq!(primary_mode(Some(&row), &saved), "coop");
        assert_eq!(mode_label(primary_mode(None, &saved), Locale::En), "Co-op");
        assert_eq!(primary_mode(Some(&row), &["!buy".into()]), "unknown");
        assert_eq!(mode_label(primary_mode(None, &[]), Locale::Zh), "未知");
    }

    #[test]
    fn ascending_descending_and_restore_are_stable_with_missing_values_last() {
        let mut rows = (0..5).map(sample).collect::<Vec<_>>();
        for (row, ms) in rows
            .iter_mut()
            .zip([Some(32), None, Some(8), Some(32), None])
        {
            row.ping_ms = ms;
        }
        let mut sort = Sort::default();
        for expected in [[2, 0, 3, 1, 4], [0, 3, 2, 1, 4], [0, 1, 2, 3, 4]] {
            sort.toggle(Field::Ping);
            assert_eq!(sort.order(&rows, Locale::Zh), expected);
        }
        for (row, name) in rows
            .iter_mut()
            .zip(["Map 10", "map 2", " ", "MAP 2", "map 3"])
        {
            row.name = name.to_string();
        }
        sort.toggle(Field::Name);
        assert_eq!(sort.order(&rows, Locale::En), [1, 3, 4, 0, 2]);
        sort.toggle(Field::Name);
        assert_eq!(sort.order(&rows, Locale::En), [0, 4, 1, 3, 2]);
    }
}
