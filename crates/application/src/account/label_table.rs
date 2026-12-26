use std::collections::{BTreeMap, BTreeSet, HashMap};

use time::OffsetDateTime;

use domain::{
    account::{LabelAccess, Owner, UserId},
    eth::{EthAddress, SourceKind},
    registry::Scope,
};

use crate::account::labels::{MAX_LABEL_BATCH, VisibleLabel};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabelOrigin {
    User,
    Team,
    Global,
    Canvas,
    Case,
    Shared,
    Provider,
}

#[derive(Clone, Debug)]
pub struct ProviderLabel {
    pub chain_id: u64,
    pub address: EthAddress,
    pub value: String,
    pub source: String,
    pub warning: bool,
    pub fetched_at: Option<u64>,
}

#[derive(Clone, Debug)]
pub enum LabelRow {
    Own(Box<VisibleLabel>),
    Provider(ProviderLabel),
}

#[derive(Clone, Debug, Default)]
pub struct LabelFilter {
    pub chain_ids: Vec<u64>,
    pub origins: Vec<LabelOrigin>,
    pub kinds: Vec<SourceKind>,
    pub sources: Vec<String>,
    pub authors: Vec<UserId>,
    pub from: Option<OffsetDateTime>,
    pub until: Option<OffsetDateTime>,
    pub text: Option<String>,
    pub conflicts_only: bool,
}

#[derive(Clone, Debug)]
pub struct LabelGroup {
    pub chain_id: u64,
    pub address: EthAddress,
    pub conflict: bool,
    pub rows: Vec<(LabelRow, bool)>,
}

#[derive(Clone, Debug, Default)]
pub struct LabelPage {
    pub groups: Vec<LabelGroup>,
    pub total_addresses: usize,
    pub total_labels: usize,
    pub conflicts: usize,
    pub writable: Vec<VisibleLabel>,
    pub writable_truncated: bool,
    pub sources: Vec<String>,
    pub authors: Vec<UserId>,
}

impl LabelRow {
    fn chain_id(&self) -> u64 {
        match self {
            Self::Own(visible) => visible.label.chain_id,
            Self::Provider(label) => label.chain_id,
        }
    }

    fn address(&self) -> EthAddress {
        match self {
            Self::Own(visible) => visible.label.address,
            Self::Provider(label) => label.address,
        }
    }

    fn value(&self) -> &str {
        match self {
            Self::Own(visible) => visible.label.value.as_str(),
            Self::Provider(label) => &label.value,
        }
    }

    fn source_name(&self) -> &str {
        match self {
            Self::Own(visible) => &visible.label.source.name,
            Self::Provider(label) => &label.source,
        }
    }

    fn kind(&self) -> SourceKind {
        match self {
            Self::Own(visible) => visible.label.source.kind,
            Self::Provider(_) => SourceKind::Provider,
        }
    }

    fn origin(&self) -> LabelOrigin {
        let Self::Own(visible) = self else {
            return LabelOrigin::Provider;
        };
        if visible.via.is_some() {
            return LabelOrigin::Shared;
        }
        match visible.label.scope {
            Scope::Global => LabelOrigin::Global,
            Scope::Canvas(_) => LabelOrigin::Canvas,
            Scope::Case(_) => LabelOrigin::Case,
            Scope::Owned(Owner::User(_)) => LabelOrigin::User,
            Scope::Owned(Owner::Team(_)) => LabelOrigin::Team,
        }
    }

    fn author(&self) -> Option<UserId> {
        match self {
            Self::Own(visible) => Some(visible.label.created_by),
            Self::Provider(_) => None,
        }
    }

    fn changed_at(&self) -> Option<OffsetDateTime> {
        match self {
            Self::Own(visible) => Some(visible.label.updated_at),
            Self::Provider(label) => label
                .fetched_at
                .and_then(|at| i64::try_from(at).ok())
                .and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok()),
        }
    }

    fn mentions(&self, text: &str) -> bool {
        let address = self.address();
        let found = |field: &str| field.to_lowercase().contains(text);
        if found(self.value())
            || found(self.source_name())
            || found(&address.to_string())
            || found(&address.tron_base58())
        {
            return true;
        }
        match self {
            Self::Own(visible) => {
                found(&visible.label.note) || found(&visible.label.source.reference)
            }
            Self::Provider(_) => false,
        }
    }

    fn matches(&self, filter: &LabelFilter) -> bool {
        let changed = self.changed_at();
        let any_of = |chosen: bool, empty: bool| empty || chosen;
        any_of(
            filter.origins.contains(&self.origin()),
            filter.origins.is_empty(),
        ) && any_of(filter.kinds.contains(&self.kind()), filter.kinds.is_empty())
            && any_of(
                filter
                    .sources
                    .iter()
                    .any(|source| source == self.source_name()),
                filter.sources.is_empty(),
            )
            && any_of(
                self.author()
                    .is_some_and(|author| filter.authors.contains(&author)),
                filter.authors.is_empty(),
            )
            && filter
                .from
                .is_none_or(|from| changed.is_some_and(|at| at >= from))
            && filter
                .until
                .is_none_or(|until| changed.is_some_and(|at| at < until))
            && filter
                .text
                .as_deref()
                .is_none_or(|text| self.mentions(text))
    }
}

fn disagree(rows: &[LabelRow]) -> bool {
    let mut by_source: HashMap<(&str, &str), BTreeSet<String>> = HashMap::new();
    for row in rows {
        by_source
            .entry((row.kind().as_str(), row.source_name()))
            .or_default()
            .insert(row.value().trim().to_lowercase());
    }
    let sets: Vec<&BTreeSet<String>> = by_source.values().collect();
    sets.iter().enumerate().any(|(index, left)| {
        sets[index + 1..]
            .iter()
            .any(|right| left.is_disjoint(right))
    })
}

pub fn label_page(
    rows: Vec<LabelRow>,
    filter: &LabelFilter,
    offset: usize,
    limit: usize,
) -> LabelPage {
    let mut sources = BTreeSet::new();
    let mut authors = Vec::new();
    let mut grouped: BTreeMap<(u64, String), Vec<LabelRow>> = BTreeMap::new();
    for row in rows {
        if !filter.chain_ids.is_empty() && !filter.chain_ids.contains(&row.chain_id()) {
            continue;
        }
        sources.insert(row.source_name().to_owned());
        if let Some(author) = row.author()
            && !authors.contains(&author)
        {
            authors.push(author);
        }
        grouped
            .entry((row.chain_id(), row.address().to_string()))
            .or_default()
            .push(row);
    }

    let mut page = LabelPage {
        sources: sources.into_iter().collect(),
        authors,
        ..LabelPage::default()
    };
    for ((chain_id, _), rows) in grouped {
        let conflict = disagree(&rows);
        if filter.conflicts_only && !conflict {
            continue;
        }
        let rows: Vec<(LabelRow, bool)> = rows
            .into_iter()
            .map(|row| {
                let matched = row.matches(filter);
                (row, matched)
            })
            .collect();
        let matched = rows.iter().filter(|(_, matched)| *matched).count();
        let Some(address) = rows.first().map(|(row, _)| row.address()) else {
            continue;
        };
        if matched == 0 {
            continue;
        }
        for (row, matched) in &rows {
            if let LabelRow::Own(visible) = row
                && *matched
                && visible.access == LabelAccess::Write
            {
                if page.writable.len() < MAX_LABEL_BATCH {
                    page.writable.push((**visible).clone());
                } else {
                    page.writable_truncated = true;
                }
            }
        }
        let index = page.total_addresses;
        page.total_addresses += 1;
        page.total_labels += matched;
        page.conflicts += usize::from(conflict);
        if index >= offset && page.groups.len() < limit {
            page.groups.push(LabelGroup {
                chain_id,
                address,
                conflict,
                rows,
            });
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provided(byte: u8, value: &str, source: &str) -> LabelRow {
        LabelRow::Provider(ProviderLabel {
            chain_id: 1,
            address: EthAddress::from([byte; 20]),
            value: value.to_owned(),
            source: source.to_owned(),
            warning: false,
            fetched_at: Some(100),
        })
    }

    #[test]
    fn sources_conflict_only_when_they_share_no_value() {
        let rows = vec![
            provided(1, "Binance", "a"),
            provided(1, "binance", "b"),
            provided(1, "Exchange", "b"),
            provided(2, "Binance", "a"),
            provided(2, "Scam", "b"),
            provided(3, "Binance", "a"),
            provided(3, "Hot wallet", "a"),
        ];
        let page = label_page(rows, &LabelFilter::default(), 0, 10);
        assert_eq!((page.total_addresses, page.conflicts), (3, 1));
        assert!(page.groups[1].conflict);
    }

    #[test]
    fn a_filtered_group_keeps_its_other_labels_and_marks_the_matches() {
        let rows = vec![provided(1, "Binance", "a"), provided(1, "Scam", "b")];
        let filter = LabelFilter {
            sources: vec!["b".to_owned()],
            conflicts_only: true,
            ..LabelFilter::default()
        };
        let page = label_page(rows, &filter, 0, 10);
        assert_eq!((page.total_addresses, page.total_labels), (1, 1));
        assert_eq!(page.groups[0].rows.len(), 2);
        assert_eq!(page.sources, ["a", "b"]);
    }

    #[test]
    fn values_of_one_filter_add_up() {
        let rows = vec![
            provided(1, "x", "a"),
            provided(2, "x", "b"),
            provided(3, "x", "c"),
        ];
        let filter = LabelFilter {
            sources: vec!["a".to_owned(), "c".to_owned()],
            kinds: vec![SourceKind::Provider],
            ..LabelFilter::default()
        };
        let page = label_page(rows, &filter, 0, 10);
        assert_eq!((page.total_addresses, page.total_labels), (2, 2));
    }

    #[test]
    fn pages_count_every_matching_address() {
        let rows = (1..=5).map(|byte| provided(byte, "x", "a")).collect();
        let page = label_page(rows, &LabelFilter::default(), 4, 2);
        assert_eq!((page.total_addresses, page.groups.len()), (5, 1));
    }
}
