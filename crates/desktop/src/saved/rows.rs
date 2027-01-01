use super::*;
use crate::{
    models::{Favorite, HistoryRecord},
    table::{COLLATOR, compare},
};
use chrono::{DateTime, Utc};
use std::collections::HashMap;

#[derive(Clone)]
pub(super) struct Row {
    pub id: String,
    pub records: Vec<SavedRecord>,
    pub target: Target,
    pub custom_name: Option<String>,
    pub notes: String,
    pub tags: Vec<String>,
    pub connected: Option<DateTime<Utc>>,
    pub count: u64,
    pub map: String,
    pub population: Option<(u32, u32)>,
}

impl From<&Favorite> for Row {
    fn from(f: &Favorite) -> Self {
        Self {
            id: f.id.clone(),
            records: vec![f.into()],
            target: f.into(),
            custom_name: f.custom_name.clone().filter(|s| !s.trim().is_empty()),
            notes: f.notes.clone(),
            tags: f.tags.clone(),
            connected: f.last_connected_at,
            count: 0,
            map: String::new(),
            population: None,
        }
    }
}

impl Row {
    pub fn snapshot(&self) -> Option<&ServerSnapshot> {
        self.target.fallback_snapshot.as_ref()
    }
    pub fn name(&self) -> &str {
        self.custom_name
            .as_deref()
            .or_else(|| {
                self.snapshot()
                    .map(|s| s.name.as_str())
                    .filter(|n| !n.is_empty())
            })
            .or(self
                .target
                .fallback_name
                .as_deref()
                .filter(|n| !n.is_empty()))
            .unwrap_or(&self.target.address)
    }
    pub fn map(&self) -> &str {
        self.snapshot().map_or(&self.map, |s| &s.map)
    }
    pub fn players(&self) -> Option<(u32, u32)> {
        self.snapshot()
            .map(|s| (s.players, s.max_players))
            .or(self.population)
    }
    pub fn mode(&self) -> &'static str {
        table::primary_mode(self.snapshot(), &self.tags)
    }
    pub fn matches(&self, query: &str, locale: Locale) -> bool {
        query.is_empty()
            || [
                self.name(),
                &self.target.address,
                self.map(),
                &self.notes,
                table::mode_label(self.mode(), locale),
            ]
            .iter()
            .any(|s| s.to_lowercase().contains(query))
            || self
                .tags
                .iter()
                .any(|tag| tag.to_lowercase().contains(query))
    }
    pub fn apply(&mut self, snapshot: &ServerSnapshot) {
        if snapshot.validate_for(&self.target.address).is_ok() {
            self.target.server_id = snapshot
                .server_id
                .clone()
                .or_else(|| self.target.server_id.clone());
            self.target.fallback_snapshot = Some(snapshot.clone());
        }
    }
}

/// list_history returns newest first. A server id can span different endpoints; keep all
/// record ids for deletion, but never borrow an older endpoint's query/game port.
pub(super) fn history(records: &[HistoryRecord]) -> Vec<Row> {
    let mut result: Vec<Row> = Vec::new();
    let mut by_server: HashMap<&str, usize> = HashMap::new();
    for record in records {
        let server = record
            .server_id
            .as_ref()
            .or_else(|| {
                record
                    .last_snapshot
                    .as_ref()
                    .and_then(|s| s.server_id.as_ref())
            })
            .filter(|id| !id.is_empty());
        if let Some(&index) = server.and_then(|id| by_server.get(id.as_str())) {
            let row = &mut result[index];
            row.records.push(record.into());
            row.count += u64::from(record.connection_count);
        } else {
            if let Some(id) = server {
                by_server.insert(id, result.len());
            }
            let mut target: Target = record.into();
            target.server_id = server.cloned();
            result.push(Row {
                id: record.id.clone(),
                records: vec![record.into()],
                target,
                custom_name: None,
                notes: String::new(),
                tags: vec![],
                connected: Some(record.connected_at),
                count: u64::from(record.connection_count),
                map: record.map.clone(),
                population: Some((record.players, record.max_players)),
            });
        }
    }
    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColumnId {
    Select,
    Name,
    Address,
    Map,
    Players,
    Ping,
    Tags,
    Connected,
    Count,
    Actions,
}

impl ColumnId {
    pub(super) fn order(self, rows: &mut [Row], asc: bool, l: Locale) {
        match self {
            Self::Players => rows.sort_by(|a, b| {
                compare(
                    a.players().map(|p| p.0),
                    b.players().map(|p| p.0),
                    asc,
                    Ord::cmp,
                )
            }),
            Self::Ping => rows.sort_by(|a, b| {
                compare(
                    a.snapshot().and_then(|v| v.ping_ms),
                    b.snapshot().and_then(|v| v.ping_ms),
                    asc,
                    Ord::cmp,
                )
            }),
            Self::Connected => {
                rows.sort_by(|a, b| compare(a.connected, b.connected, asc, Ord::cmp))
            }
            Self::Count => {
                rows.sort_by(|a, b| compare(Some(a.count), Some(b.count), asc, Ord::cmp))
            }
            _ => {
                let value = |r: &Row| match self {
                    Self::Name => r.name().to_owned(),
                    Self::Address => r.target.address.clone(),
                    Self::Map => r.map().to_owned(),
                    Self::Tags => table::mode_label(r.mode(), l).to_owned(),
                    _ => String::new(),
                };
                rows.sort_by(|a, b| {
                    let a = value(a);
                    let b = value(b);
                    compare(
                        (!a.trim().is_empty()).then_some(a.as_str()),
                        (!b.trim().is_empty()).then_some(b.as_str()),
                        asc,
                        |a, b| COLLATOR.compare(a, b),
                    )
                });
            }
        }
    }
}
