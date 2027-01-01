use crate::errors::{AppError, AppResult};
use crate::models::{
    CustomRuleBlock, CustomRulePriority, ServerFilters, ServerQueryParams, ServerSnapshot,
    ServerSort,
};
use crate::steam_launcher;
use regex::{Regex, RegexBuilder};
use std::collections::HashSet;
use std::ops::RangeInclusive;

// Compare exact map names so community maps with campaign-like prefixes stay third-party.
const OFFICIAL_MAPS: &str = "
c1m1_hotel c1m2_streets c1m3_mall c1m4_atrium
c2m1_highway c2m2_fairgrounds c2m3_coaster c2m4_barns c2m5_concert
c3m1_plankcountry c3m2_swamp c3m3_shantytown c3m4_plantation
c4m1_milltown_a c4m2_sugarmill_a c4m3_sugarmill_b c4m4_milltown_b c4m5_milltown_escape
c5m1_waterfront c5m2_park c5m3_cemetery c5m4_quarter c5m5_bridge
c6m1_riverbank c6m2_bedlam c6m3_port
c7m1_docks c7m2_barge c7m3_port
c8m1_apartment c8m2_subway c8m3_sewers c8m4_interior c8m5_rooftop
c9m1_alleys c9m2_lots
c10m1_caves c10m2_drainage c10m3_ranchhouse c10m4_mainstreet c10m5_houseboat
c11m1_greenhouse c11m2_offices c11m3_garage c11m4_terminal c11m5_runway
c12m1_hilltop c12m2_traintunnel c12m3_bridge c12m4_barn c12m5_cornfield
c13m1_alpinecreek c13m2_southpinestream c13m3_memorialbridge c13m4_cutthroatcreek
c14m1_junkyard c14m2_lighthouse
";

const MODES: [&str; 5] = ["coop", "versus", "realism", "survival", "scavenge"];

pub(super) fn select<'a>(
    servers: &'a [ServerSnapshot],
    params: &ServerQueryParams,
) -> AppResult<Vec<&'a ServerSnapshot>> {
    let filters = &params.filters;
    let whitelist = Rules::compile(&filters.custom_rules.whitelist)?;
    let blacklist = Rules::compile(&filters.custom_rules.blacklist)?;
    let addresses: HashSet<&str> = params
        .addresses
        .iter()
        .flatten()
        .map(String::as_str)
        .collect();
    let query = filters.query.trim().to_lowercase();
    let mut items = servers
        .iter()
        .filter(|server| {
            if (!addresses.is_empty() && !addresses.contains(server.address.as_str()))
                || !matches_categories(server, filters)
                || (!query.is_empty()
                    && !server.name.to_lowercase().contains(&query)
                    && !server.address.contains(&query))
            {
                return false;
            }
            let allowed = whitelist.matches(server);
            if !whitelist.is_empty() && !allowed {
                return false;
            }
            (allowed && filters.custom_rules.priority == CustomRulePriority::Whitelist)
                || !blacklist.matches(server)
        })
        .collect::<Vec<_>>();

    // Stable sorting preserves Steam's order for ties across pages of the same snapshot.
    match params.sort {
        ServerSort::None => {}
        ServerSort::PlayersDesc => items.sort_by_key(|s| std::cmp::Reverse(s.players)),
        ServerSort::PlayersAsc => items.sort_by_key(|s| s.players),
    }
    Ok(items)
}

fn matches_categories(server: &ServerSnapshot, filters: &ServerFilters) -> bool {
    if (server.players == 0 && !filters.show_empty) || (server.players > 0 && !filters.show_online)
    {
        return false;
    }
    if !filters.show_official || !filters.show_third {
        let official = OFFICIAL_MAPS
            .split_ascii_whitespace()
            .any(|map| map.eq_ignore_ascii_case(&server.map));
        if (official && !filters.show_official) || (!official && !filters.show_third) {
            return false;
        }
    }
    let mut known = false;
    for tag in &server.mode_tags {
        if MODES.iter().any(|mode| mode.eq_ignore_ascii_case(tag)) {
            known = true;
            if filters
                .mode_selections
                .iter()
                .any(|mode| mode.eq_ignore_ascii_case(tag))
            {
                return true;
            }
        }
    }
    !known && filters.mode_selections.iter().any(|mode| mode == "unknown")
}

struct Rules {
    addresses: Vec<(String, Vec<RangeInclusive<u16>>)>,
    names: Vec<Regex>,
}

impl Rules {
    fn compile(block: &CustomRuleBlock) -> AppResult<Self> {
        let mut rules = Self {
            addresses: Vec::new(),
            names: Vec::new(),
        };
        for (index, line) in block.ip.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let invalid =
                || AppError::InvalidSettings(format!("Invalid IP rule on line {}", index + 1));
            let (host, ports) = line
                .split_once(':')
                .map_or((line, None), |(h, p)| (h, Some(p)));
            let host = steam_launcher::parse_server_address(&format!("{}:1", host.trim()))
                .map_err(|_| invalid())?
                .ip;
            let mut ranges = Vec::new();
            if let Some(ports) = ports {
                for part in ports.split(',') {
                    let (start, end) = part.split_once('-').unwrap_or((part, part));
                    let start = start.trim().parse::<u16>().map_err(|_| invalid())?;
                    let end = end.trim().parse::<u16>().map_err(|_| invalid())?;
                    if start == 0 || end < start {
                        return Err(invalid());
                    }
                    ranges.push(start..=end);
                }
            }
            rules.addresses.push((host, ranges));
        }
        for (index, line) in block.text.lines().enumerate() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let invalid =
                || AppError::InvalidSettings(format!("Invalid text rule on line {}", index + 1));
            let (pattern, flags) = match line.strip_prefix('/') {
                Some(rest) => {
                    let (expression, flags) = rest.rsplit_once('/').ok_or_else(invalid)?;
                    if !flags
                        .chars()
                        .all(|f| matches!(f, 'i' | 'm' | 's' | 'g' | 'u'))
                    {
                        return Err(invalid());
                    }
                    (expression.to_string(), flags)
                }
                None => (regex::escape(line), "i"),
            };
            rules.names.push(
                RegexBuilder::new(&pattern)
                    .case_insensitive(flags.contains('i'))
                    .multi_line(flags.contains('m'))
                    .dot_matches_new_line(flags.contains('s'))
                    .size_limit(512 * 1024)
                    .build()
                    .map_err(|_| invalid())?,
            );
        }
        Ok(rules)
    }

    fn is_empty(&self) -> bool {
        self.addresses.is_empty() && self.names.is_empty()
    }

    fn matches(&self, server: &ServerSnapshot) -> bool {
        self.addresses.iter().any(|(ip, ports)| {
            ip.eq_ignore_ascii_case(&server.ip)
                && (ports.is_empty() || ports.iter().any(|p| p.contains(&server.port)))
        }) || self.names.iter().any(|rule| rule.is_match(&server.name))
    }
}
