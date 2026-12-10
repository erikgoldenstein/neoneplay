use crate::jsonld::PropertyRow;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FieldDiffKind {
    Added,
    Modified,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldDiff {
    pub row_id: String,
    pub predicate_iri: String,
    pub label: String,
    pub old_value: Option<String>,
    pub new_value: Option<String>,
    pub kind: FieldDiffKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistorySource {
    LiveWatch,
    ManualReload,
    LocalPatch,
    AuditTrail,
}

impl HistorySource {
    pub fn label(self) -> &'static str {
        match self {
            Self::LiveWatch => "Live Watch",
            Self::ManualReload => "Reload",
            Self::LocalPatch => "Local PATCH",
            Self::AuditTrail => "Audit Trail",
        }
    }
}

/// A recorded change event on an open Logistics Object (powers live diff visualization & History Drawer).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangeHistoryEntry {
    pub id: Uuid,
    pub timestamp: DateTime<Utc>,
    pub lo_uri: String,
    pub lo_type: String,
    pub from_revision: Option<u64>,
    pub to_revision: Option<u64>,
    pub source: HistorySource,
    pub actor: Option<String>,
    pub diffs: Vec<FieldDiff>,
}

/// A cached revision snapshot of a Logistics Object for instant local revision comparison & history browsing.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoSnapshot {
    pub captured_at: DateTime<Utc>,
    pub revision: Option<u64>,
    pub rows: Vec<PropertyRow>,
    pub body: Value,
}

/// Compute exact field-by-field diffs between two flattened `PropertyRow` snapshots.
pub fn diff_property_rows(prev: &[PropertyRow], next: &[PropertyRow]) -> Vec<FieldDiff> {
    let prev_map: HashMap<&str, &PropertyRow> = prev.iter().map(|r| (r.id.as_str(), r)).collect();
    let next_map: HashMap<&str, &PropertyRow> = next.iter().map(|r| (r.id.as_str(), r)).collect();

    let mut diffs = Vec::new();

    for row in next {
        if row.is_embedded_obj {
            continue;
        }
        match prev_map.get(row.id.as_str()) {
            None => diffs.push(FieldDiff {
                row_id: row.id.clone(),
                predicate_iri: row.predicate_iri.clone(),
                label: row.label.clone(),
                old_value: None,
                new_value: Some(row.value.clone()),
                kind: FieldDiffKind::Added,
            }),
            Some(old) if old.value != row.value => diffs.push(FieldDiff {
                row_id: row.id.clone(),
                predicate_iri: row.predicate_iri.clone(),
                label: row.label.clone(),
                old_value: Some(old.value.clone()),
                new_value: Some(row.value.clone()),
                kind: FieldDiffKind::Modified,
            }),
            _ => {}
        }
    }

    for old in prev {
        if old.is_embedded_obj {
            continue;
        }
        if !next_map.contains_key(old.id.as_str()) {
            diffs.push(FieldDiff {
                row_id: old.id.clone(),
                predicate_iri: old.predicate_iri.clone(),
                label: old.label.clone(),
                old_value: Some(old.value.clone()),
                new_value: None,
                kind: FieldDiffKind::Removed,
            });
        }
    }

    diffs.sort_by(|a, b| a.label.cmp(&b.label));
    diffs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, label: &str, val: &str) -> PropertyRow {
        PropertyRow {
            id: id.into(),
            parent_iri: "https://neone.test/lo/1".into(),
            predicate_iri: format!("https://onerecord.iata.org/ns/cargo#{label}"),
            label: label.into(),
            description: String::new(),
            value: val.into(),
            datatype_iri: "http://www.w3.org/2001/XMLSchema#string".into(),
            indentation: 0,
            array_index: 0,
            is_editable: true,
            is_external_lo: false,
            is_embedded_obj: false,
            is_url: false,
            is_valid: true,
            is_added: false,
        }
    }

    #[test]
    fn detects_added_modified_and_removed_fields() {
        let prev = vec![
            row("r1", "goodsDescription", "Flowers"),
            row("r2", "specialHandling", "PER"),
        ];
        let next = vec![
            row("r1", "goodsDescription", "Fresh Tulips"),
            row("r3", "totalPieceCount", "12"),
        ];

        let diffs = diff_property_rows(&prev, &next);
        assert_eq!(diffs.len(), 3);
        assert!(diffs.iter().any(|d| d.label == "goodsDescription"
            && d.kind == FieldDiffKind::Modified
            && d.old_value.as_deref() == Some("Flowers")
            && d.new_value.as_deref() == Some("Fresh Tulips")));
        assert!(diffs.iter().any(|d| d.label == "specialHandling"
            && d.kind == FieldDiffKind::Removed));
        assert!(diffs.iter().any(|d| d.label == "totalPieceCount"
            && d.kind == FieldDiffKind::Added));
    }
}
