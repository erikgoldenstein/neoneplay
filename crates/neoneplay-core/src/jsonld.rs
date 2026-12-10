use neoneplay_ontology::{API_NS, CARGO_NS, OntologyRegistry, XSD_NS};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

/// A flattened property row rendered inside `LOCard`'s `PropList`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PropertyRow {
    pub id: String,
    pub parent_iri: String,
    pub predicate_iri: String,
    pub label: String,
    pub description: String,
    pub value: String,
    pub datatype_iri: String,
    pub indentation: usize,
    pub array_index: usize,
    pub is_editable: bool,
    pub is_external_lo: bool,
    pub is_embedded_obj: bool,
    pub is_url: bool,
    pub is_valid: bool,
    pub is_added: bool,
}

/// An outgoing link from one Logistics Object to another Logistics Object URI.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PropertyLink {
    pub label: String,
    pub predicate_iri: String,
    pub target_uri: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum StagedOp {
    Add,
    Change,
    Delete,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StagedChange {
    pub op: StagedOp,
    pub parent_iri: String,
    pub predicate_iri: String,
    pub label: String,
    pub datatype_iri: String,
    pub old_value: String,
    pub new_value: String,
    /// When adding an embedded object, optional class local name (e.g. `Address`).
    pub embedded_class: Option<String>,
}

pub fn is_valid_http_url(s: &str) -> bool {
    url::Url::parse(s)
        .map(|u| u.scheme() == "http" || u.scheme() == "https")
        .unwrap_or(false)
}

/// Recursively resolves a JSON-LD `@graph` document rooted at `root_id`,
/// handling nested objects, arrays, blank nodes (`_:b...`), and cycles safely.
pub fn resolve_graph_recursive(jsonld: &Value, root_id: &str) -> Value {
    let Some(graph) = jsonld.get("@graph").and_then(Value::as_array) else {
        return jsonld.clone();
    };

    let mut index: HashMap<&str, &Value> = HashMap::new();
    for node in graph {
        if let Some(id) = node.get("@id").and_then(Value::as_str) {
            index.insert(id, node);
        }
    }

    let root = index
        .get(root_id)
        .copied()
        .or_else(|| {
            // Fallback: match by suffix or pick first node with @type
            graph
                .iter()
                .find(|n| n.get("@id").and_then(Value::as_str) == Some(root_id))
                .or_else(|| graph.first())
        });

    let Some(root_val) = root else {
        return jsonld.clone();
    };

    let mut visiting = HashSet::new();
    visiting.insert(root_id.to_string());
    resolve_node(root_val, &index, &mut visiting)
}

fn resolve_node(
    val: &Value,
    index: &HashMap<&str, &Value>,
    visiting: &mut HashSet<String>,
) -> Value {
    match val {
        Value::Object(map) => {
            // If this is a pure reference `{"@id": "..."}` to a blank node or embedded node inside @graph, inline it.
            if map.len() == 1 {
                if let Some(ref_id) = map.get("@id").and_then(Value::as_str) {
                    if !is_valid_http_url(ref_id) && !visiting.contains(ref_id) {
                        if let Some(target) = index.get(ref_id) {
                            visiting.insert(ref_id.to_string());
                            let resolved = resolve_node(target, index, visiting);
                            visiting.remove(ref_id);
                            return resolved;
                        }
                    }
                }
            }

            let mut out = Map::new();
            for (k, v) in map {
                if k == "@context" {
                    continue;
                }
                out.insert(k.clone(), resolve_node(v, index, visiting));
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| resolve_node(item, index, visiting))
                .collect(),
        ),
        other => other.clone(),
    }
}

/// Extract `@type` string (taking first if `@type` is an array).
pub fn extract_type_iri(node: &Value) -> Option<String> {
    match node.get("@type") {
        Some(Value::String(s)) => Some(expand_iri(s)),
        Some(Value::Array(arr)) => arr
            .first()
            .and_then(Value::as_str)
            .map(expand_iri),
        _ => None,
    }
}

pub fn expand_iri(raw: &str) -> String {
    if let Some(local) = raw.strip_prefix("cargo:") {
        format!("{CARGO_NS}{local}")
    } else if let Some(local) = raw.strip_prefix("api:") {
        format!("{API_NS}{local}")
    } else if raw.starts_with("http://") || raw.starts_with("https://") {
        raw.to_string()
    } else {
        format!("{CARGO_NS}{raw}")
    }
}

pub fn short_type_name(iri: &str) -> String {
    iri.rsplit_once('#')
        .or_else(|| iri.rsplit_once('/'))
        .map(|(_, t)| t.to_string())
        .unwrap_or_else(|| iri.to_string())
}

/// Flatten a resolved JSON-LD Logistics Object into display rows and outgoing LO links.
pub fn flatten_properties(
    node: &Value,
    root_uri: &str,
    registry: &OntologyRegistry,
) -> (Vec<PropertyRow>, Vec<PropertyLink>) {
    let mut rows = Vec::new();
    let mut links = Vec::new();

    if let Some(obj) = node.as_object() {
        let mut keys: Vec<_> = obj.keys().filter(|k| !k.starts_with('@')).collect();
        keys.sort();
        for key in keys {
            if let Some(val) = obj.get(key) {
                flatten_value(
                    val,
                    key,
                    root_uri,
                    0,
                    0,
                    registry,
                    &mut rows,
                    &mut links,
                );
            }
        }
    }

    (rows, links)
}

#[allow(clippy::too_many_arguments)]
fn flatten_value(
    val: &Value,
    raw_prop: &str,
    parent_iri: &str,
    indentation: usize,
    array_index: usize,
    registry: &OntologyRegistry,
    rows: &mut Vec<PropertyRow>,
    links: &mut Vec<PropertyLink>,
) {
    if let Value::Array(items) = val {
        for (i, item) in items.iter().enumerate() {
            flatten_value(
                item,
                raw_prop,
                parent_iri,
                indentation,
                i + 1,
                registry,
                rows,
                links,
            );
        }
        return;
    }

    let predicate_iri = expand_iri(raw_prop);
    let prop_def = registry.find_property(&predicate_iri);
    let (label, description, default_datatype, is_valid) = match prop_def {
        Some(p) => (
            p.local_name.clone(),
            p.description.clone(),
            p.ranges
                .first()
                .cloned()
                .unwrap_or_else(|| format!("{XSD_NS}string")),
            true,
        ),
        None => (
            short_type_name(&predicate_iri),
            "Custom or unrecognized ONE Record property".to_string(),
            format!("{XSD_NS}string"),
            false,
        ),
    };

    let row_id = format!("{parent_iri}::{predicate_iri}::{array_index}");

    match val {
        Value::Object(map) => {
            if let Some(val_field) = map.get("@value") {
                let dtype = map
                    .get("@type")
                    .and_then(Value::as_str)
                    .map(ToString::to_string)
                    .unwrap_or(default_datatype);
                let text = match val_field {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                };
                rows.push(PropertyRow {
                    id: row_id,
                    parent_iri: parent_iri.to_string(),
                    predicate_iri,
                    label,
                    description,
                    value: text,
                    datatype_iri: dtype,
                    indentation,
                    array_index,
                    is_editable: true,
                    is_external_lo: false,
                    is_embedded_obj: false,
                    is_url: false,
                    is_valid,
                    is_added: false,
                });
            } else if let Some(id_str) = map.get("@id").and_then(Value::as_str) {
                let is_http = is_valid_http_url(id_str);
                let has_nested_fields = map.keys().any(|k| !k.starts_with('@'));
                if is_http && !has_nested_fields {
                    // External Logistics Object or CodeList URI
                    let is_code_list = id_str.starts_with(neoneplay_ontology::CODE_LISTS_NS);
                    if !is_code_list {
                        links.push(PropertyLink {
                            label: label.clone(),
                            predicate_iri: predicate_iri.clone(),
                            target_uri: id_str.to_string(),
                        });
                    }
                    rows.push(PropertyRow {
                        id: row_id,
                        parent_iri: parent_iri.to_string(),
                        predicate_iri,
                        label,
                        description,
                        value: id_str.to_string(),
                        datatype_iri: default_datatype,
                        indentation,
                        array_index,
                        is_editable: true,
                        is_external_lo: !is_code_list,
                        is_embedded_obj: false,
                        is_url: is_code_list,
                        is_valid,
                        is_added: false,
                    });
                } else {
                    // Embedded Object (blank node or inlined object)
                    rows.push(PropertyRow {
                        id: row_id,
                        parent_iri: parent_iri.to_string(),
                        predicate_iri,
                        label,
                        description,
                        value: id_str.to_string(),
                        datatype_iri: extract_type_iri(val).unwrap_or(default_datatype),
                        indentation,
                        array_index,
                        is_editable: false,
                        is_external_lo: false,
                        is_embedded_obj: true,
                        is_url: false,
                        is_valid,
                        is_added: false,
                    });
                    let mut child_keys: Vec<_> =
                        map.keys().filter(|k| !k.starts_with('@')).collect();
                    child_keys.sort();
                    for ck in child_keys {
                        if let Some(cv) = map.get(ck) {
                            flatten_value(
                                cv,
                                ck,
                                id_str,
                                indentation + 1,
                                0,
                                registry,
                                rows,
                                links,
                            );
                        }
                    }
                }
            } else {
                // Anonymous embedded object without @id
                let anon_id = format!("_:anon_{}", rows.len());
                rows.push(PropertyRow {
                    id: row_id,
                    parent_iri: parent_iri.to_string(),
                    predicate_iri,
                    label,
                    description,
                    value: anon_id.clone(),
                    datatype_iri: extract_type_iri(val).unwrap_or(default_datatype),
                    indentation,
                    array_index,
                    is_editable: false,
                    is_external_lo: false,
                    is_embedded_obj: true,
                    is_url: false,
                    is_valid,
                    is_added: false,
                });
                let mut child_keys: Vec<_> = map.keys().filter(|k| !k.starts_with('@')).collect();
                child_keys.sort();
                for ck in child_keys {
                    if let Some(cv) = map.get(ck) {
                        flatten_value(
                            cv,
                            ck,
                            &anon_id,
                            indentation + 1,
                            0,
                            registry,
                            rows,
                            links,
                        );
                    }
                }
            }
        }
        Value::String(s) => {
            let is_url = is_valid_http_url(s);
            rows.push(PropertyRow {
                id: row_id,
                parent_iri: parent_iri.to_string(),
                predicate_iri,
                label,
                description,
                value: s.clone(),
                datatype_iri: default_datatype,
                indentation,
                array_index,
                is_editable: true,
                is_external_lo: false,
                is_embedded_obj: false,
                is_url,
                is_valid,
                is_added: false,
            });
        }
        Value::Number(n) => {
            rows.push(PropertyRow {
                id: row_id,
                parent_iri: parent_iri.to_string(),
                predicate_iri,
                label,
                description,
                value: n.to_string(),
                datatype_iri: default_datatype,
                indentation,
                array_index,
                is_editable: true,
                is_external_lo: false,
                is_embedded_obj: false,
                is_url: false,
                is_valid,
                is_added: false,
            });
        }
        Value::Bool(b) => {
            rows.push(PropertyRow {
                id: row_id,
                parent_iri: parent_iri.to_string(),
                predicate_iri,
                label,
                description,
                value: b.to_string(),
                datatype_iri: format!("{XSD_NS}boolean"),
                indentation,
                array_index,
                is_editable: true,
                is_external_lo: false,
                is_embedded_obj: false,
                is_url: false,
                is_valid,
                is_added: false,
            });
        }
        Value::Null | Value::Array(_) => {}
    }
}

/// Build an IATA ONE Record API 2.3.0 `api:Change` JSON-LD payload from staged edits.
pub fn build_change_payload(
    logistics_object_uri: &str,
    revision: u64,
    description: Option<&str>,
    notify_status_change: bool,
    changes: &[StagedChange],
    registry: &OntologyRegistry,
) -> Value {
    let mut ops = Vec::new();

    for ch in changes {
        let dtype = if ch.datatype_iri.is_empty() {
            format!("{XSD_NS}string")
        } else {
            ch.datatype_iri.clone()
        };

        match ch.op {
            StagedOp::Change => {
                ops.push(make_operation(
                    "api:DELETE",
                    &ch.parent_iri,
                    &ch.predicate_iri,
                    &dtype,
                    &ch.old_value,
                ));
                ops.push(make_operation(
                    "api:ADD",
                    &ch.parent_iri,
                    &ch.predicate_iri,
                    &dtype,
                    &ch.new_value,
                ));
            }
            StagedOp::Delete => {
                ops.push(make_operation(
                    "api:DELETE",
                    &ch.parent_iri,
                    &ch.predicate_iri,
                    &dtype,
                    &ch.old_value,
                ));
            }
            StagedOp::Add => {
                ops.push(make_operation(
                    "api:ADD",
                    &ch.parent_iri,
                    &ch.predicate_iri,
                    &dtype,
                    &ch.new_value,
                ));
                // If adding an embedded object, also emit its rdf:type triple if class is specified
                if let Some(ref emb_class) = ch.embedded_class {
                    if let Some(class_def) = registry.find_class(emb_class) {
                        ops.push(make_operation(
                            "api:ADD",
                            &ch.new_value,
                            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                            "http://www.w3.org/2001/XMLSchema#anyURI",
                            &class_def.iri,
                        ));
                    }
                }
            }
        }
    }

    let summary = description.map(ToString::to_string).unwrap_or_else(|| {
        let names: Vec<_> = changes.iter().map(|c| c.label.as_str()).collect();
        format!("Change on {}", names.join(", "))
    });

    json!({
        "@context": {
            "cargo": CARGO_NS,
            "api": API_NS
        },
        "@type": "api:Change",
        "api:hasLogisticsObject": {
            "@id": logistics_object_uri
        },
        "api:hasDescription": summary,
        "api:hasOperation": ops,
        "api:hasRevision": {
            "@type": "http://www.w3.org/2001/XMLSchema#positiveInteger",
            "@value": revision.to_string()
        },
        "api:notifyRequestStatusChange": {
            "@type": "http://www.w3.org/2001/XMLSchema#boolean",
            "@value": notify_status_change.to_string()
        }
    })
}

fn make_operation(op: &str, s: &str, p: &str, datatype: &str, value: &str) -> Value {
    json!({
        "@type": "api:Operation",
        "api:op": { "@id": op },
        "api:s": s,
        "api:p": p,
        "api:o": [{
            "@type": "api:OperationObject",
            "api:hasDatatype": datatype,
            "api:hasValue": value
        }]
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_nested_graph_recursively() {
        let doc = json!({
            "@graph": [
                {
                    "@id": "https://neone.test/logistics-objects/piece-1",
                    "@type": "https://onerecord.iata.org/ns/cargo#Piece",
                    "https://onerecord.iata.org/ns/cargo#grossWeight": { "@id": "_:b1" },
                    "https://onerecord.iata.org/ns/cargo#shipment": { "@id": "https://neone.test/logistics-objects/ship-1" }
                },
                {
                    "@id": "_:b1",
                    "@type": "https://onerecord.iata.org/ns/cargo#Value",
                    "https://onerecord.iata.org/ns/cargo#numericalValue": {
                        "@type": "http://www.w3.org/2001/XMLSchema#double",
                        "@value": "42.5"
                    },
                    "https://onerecord.iata.org/ns/cargo#unit": { "@id": "_:b2" }
                },
                {
                    "@id": "_:b2",
                    "@type": "https://onerecord.iata.org/ns/cargo#MeasurementUnitCode",
                    "https://onerecord.iata.org/ns/cargo#code": "KGM"
                }
            ]
        });

        let resolved =
            resolve_graph_recursive(&doc, "https://neone.test/logistics-objects/piece-1");
        let reg = OntologyRegistry::global();
        let (rows, links) = flatten_properties(
            &resolved,
            "https://neone.test/logistics-objects/piece-1",
            reg,
        );

        assert_eq!(links.len(), 1);
        assert_eq!(
            links[0].target_uri,
            "https://neone.test/logistics-objects/ship-1"
        );
        // Nested 2 levels deep (_:b1 -> _:b2 -> code = KGM)
        assert!(rows.iter().any(|r| r.value == "42.5" && r.indentation == 1));
        assert!(rows.iter().any(|r| r.value == "KGM" && r.indentation == 2));
    }

    #[test]
    fn builds_valid_api_2_3_change_payload() {
        let reg = OntologyRegistry::global();
        let payload = build_change_payload(
            "https://neone.test/logistics-objects/piece-1",
            3,
            None,
            false,
            &[StagedChange {
                op: StagedOp::Change,
                parent_iri: "https://neone.test/logistics-objects/piece-1".into(),
                predicate_iri: format!("{CARGO_NS}goodsDescription"),
                label: "goodsDescription".into(),
                datatype_iri: format!("{XSD_NS}string"),
                old_value: "Old".into(),
                new_value: "Fresh Flowers".into(),
                embedded_class: None,
            }],
            reg,
        );
        assert_eq!(payload["@type"], "api:Change");
        assert_eq!(payload["api:hasRevision"]["@value"], "3");
        assert_eq!(payload["api:hasOperation"].as_array().unwrap().len(), 2);
    }
}
