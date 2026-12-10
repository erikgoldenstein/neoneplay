use oxrdf::{SubjectRef, TermRef};
use oxttl::TurtleParser;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::BufReader;
use std::path::PathBuf;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";
const RDFS_DOMAIN: &str = "http://www.w3.org/2000/01/rdf-schema#domain";
const RDFS_RANGE: &str = "http://www.w3.org/2000/01/rdf-schema#range";
const RDFS_LABEL: &str = "http://www.w3.org/2000/01/rdf-schema#label";
const RDFS_COMMENT: &str = "http://www.w3.org/2000/01/rdf-schema#comment";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";
const OWL_OBJECT_PROPERTY: &str = "http://www.w3.org/2002/07/owl#ObjectProperty";
const OWL_DATATYPE_PROPERTY: &str = "http://www.w3.org/2002/07/owl#DatatypeProperty";
const OWL_DEPRECATED: &str = "http://www.w3.org/2002/07/owl#deprecated";
const OWL_NAMED_INDIVIDUAL: &str = "http://www.w3.org/2002/07/owl#NamedIndividual";

const CARGO_NS: &str = "https://onerecord.iata.org/ns/cargo#";
const API_NS: &str = "https://onerecord.iata.org/ns/api#";
const CODE_LISTS_NS: &str = "https://onerecord.iata.org/ns/code-lists/";

const CARGO_LOGISTICS_OBJECT: &str = "https://onerecord.iata.org/ns/cargo#LogisticsObject";
const CARGO_LOGISTICS_EVENT: &str = "https://onerecord.iata.org/ns/cargo#LogisticsEvent";
const CARGO_CODE_LIST_ELEMENT: &str = "https://onerecord.iata.org/ns/cargo#CodeListElement";

#[derive(Debug, Default, Serialize)]
struct ClassDef {
    iri: String,
    local_name: String,
    namespace: String,
    source_ontology: String,
    label: String,
    description: String,
    superclasses: Vec<String>,
    is_logistics_object: bool,
    is_logistics_event: bool,
    is_embedded_object: bool,
    is_code_list: bool,
    deprecated: bool,
}

#[derive(Debug, Default, Serialize)]
struct PropertyDef {
    iri: String,
    local_name: String,
    namespace: String,
    source_ontology: String,
    label: String,
    description: String,
    is_object_property: bool,
    domains: Vec<String>,
    ranges: Vec<String>,
    deprecated: bool,
}

#[derive(Debug, Default, Serialize)]
struct CodeListValue {
    iri: String,
    code: String,
    label: String,
    description: String,
    code_list_class: String,
}

#[derive(Debug, Default, Serialize)]
struct GeneratedOntology {
    release_id: String,
    cargo_version: String,
    api_version: String,
    classes: BTreeMap<String, ClassDef>,
    properties: BTreeMap<String, PropertyDef>,
    code_lists: BTreeMap<String, Vec<CodeListValue>>,
}

fn local_name_of(iri: &str) -> String {
    if let Some((_, tail)) = iri.rsplit_once('#') {
        tail.to_string()
    } else if let Some((_, tail)) = iri.rsplit_once('/') {
        tail.to_string()
    } else {
        iri.to_string()
    }
}

fn namespace_of(iri: &str) -> &'static str {
    if iri.starts_with(CARGO_NS) {
        "cargo"
    } else if iri.starts_with(API_NS) {
        "api"
    } else if iri.starts_with(CODE_LISTS_NS) {
        "codes"
    } else {
        "other"
    }
}

fn is_descendant(
    iri: &str,
    target: &str,
    superclasses: &BTreeMap<String, BTreeSet<String>>,
    visited: &mut BTreeSet<String>,
) -> bool {
    if iri == target {
        return true;
    }
    if !visited.insert(iri.to_string()) {
        return false;
    }
    if let Some(parents) = superclasses.get(iri) {
        for p in parents {
            if is_descendant(p, target, superclasses, visited) {
                return true;
            }
        }
    }
    false
}

fn build_release(
    ont_root: &PathBuf,
    out_dir: &PathBuf,
    release_id: &str,
    cargo_version: &str,
    api_version: &str,
) {
    let dir = ont_root.join(release_id);
    let ttl_files = [
        dir.join("IATA-1R-DM-Ontology.ttl"),
        dir.join("ONE-Record-API-Ontology.ttl"),
        dir.join("IATA-1R-CL-Ontology.ttl"),
    ];

    for path in &ttl_files {
        println!("cargo:rerun-if-changed={}", path.display());
    }

    let mut types: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut superclasses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut domains: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut ranges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut labels: BTreeMap<String, String> = BTreeMap::new();
    let mut comments: BTreeMap<String, String> = BTreeMap::new();
    let mut deprecated: BTreeSet<String> = BTreeSet::new();

    for path in &ttl_files {
        let Ok(file) = File::open(path) else {
            continue;
        };
        let reader = BufReader::new(file);
        let parser = TurtleParser::new().for_reader(reader);

        for result in parser {
            let Ok(triple) = result else {
                continue;
            };
            let SubjectRef::NamedNode(subj) = triple.subject.as_ref() else {
                continue;
            };
            let s = subj.as_str().to_string();
            let p = triple.predicate.as_str();

            match p {
                RDF_TYPE => {
                    if let TermRef::NamedNode(obj) = triple.object.as_ref() {
                        types.entry(s).or_default().insert(obj.as_str().to_string());
                    }
                }
                RDFS_SUBCLASS_OF => {
                    if let TermRef::NamedNode(obj) = triple.object.as_ref() {
                        superclasses
                            .entry(s)
                            .or_default()
                            .insert(obj.as_str().to_string());
                    }
                }
                RDFS_DOMAIN => {
                    if let TermRef::NamedNode(obj) = triple.object.as_ref() {
                        domains
                            .entry(s)
                            .or_default()
                            .insert(obj.as_str().to_string());
                    }
                }
                RDFS_RANGE => {
                    if let TermRef::NamedNode(obj) = triple.object.as_ref() {
                        ranges
                            .entry(s)
                            .or_default()
                            .insert(obj.as_str().to_string());
                    }
                }
                RDFS_LABEL => {
                    if let TermRef::Literal(lit) = triple.object.as_ref() {
                        labels.entry(s).or_insert_with(|| lit.value().to_string());
                    }
                }
                RDFS_COMMENT => {
                    if let TermRef::Literal(lit) = triple.object.as_ref() {
                        comments.entry(s).or_insert_with(|| lit.value().to_string());
                    }
                }
                OWL_DEPRECATED => {
                    if let TermRef::Literal(lit) = triple.object.as_ref() {
                        if lit.value() == "true" {
                            deprecated.insert(s);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    let source_label = format!("ONE Record {release_id}");
    let mut generated = GeneratedOntology {
        release_id: release_id.to_string(),
        cargo_version: cargo_version.to_string(),
        api_version: api_version.to_string(),
        ..Default::default()
    };

    for (iri, rdf_types) in &types {
        let ns = namespace_of(iri);
        if ns == "other" {
            continue;
        }
        if rdf_types.contains(OWL_CLASS) {
            let local_name = local_name_of(iri);
            let is_lo = is_descendant(
                iri,
                CARGO_LOGISTICS_OBJECT,
                &superclasses,
                &mut BTreeSet::new(),
            );
            let is_le = is_descendant(
                iri,
                CARGO_LOGISTICS_EVENT,
                &superclasses,
                &mut BTreeSet::new(),
            );
            let is_cl = is_descendant(
                iri,
                CARGO_CODE_LIST_ELEMENT,
                &superclasses,
                &mut BTreeSet::new(),
            ) || ns == "codes";
            let is_embedded = ns == "cargo" && !is_lo && !is_le && !is_cl;

            generated.classes.insert(
                iri.clone(),
                ClassDef {
                    iri: iri.clone(),
                    local_name: local_name.clone(),
                    namespace: ns.to_string(),
                    source_ontology: source_label.clone(),
                    label: labels.get(iri).cloned().unwrap_or(local_name),
                    description: comments.get(iri).cloned().unwrap_or_default(),
                    superclasses: superclasses
                        .get(iri)
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default(),
                    is_logistics_object: is_lo,
                    is_logistics_event: is_le,
                    is_embedded_object: is_embedded,
                    is_code_list: is_cl,
                    deprecated: deprecated.contains(iri),
                },
            );
        }
    }

    for (iri, rdf_types) in &types {
        let ns = namespace_of(iri);
        if ns == "other" {
            continue;
        }
        let is_obj = rdf_types.contains(OWL_OBJECT_PROPERTY);
        let is_data = rdf_types.contains(OWL_DATATYPE_PROPERTY);
        if is_obj || is_data {
            let local_name = local_name_of(iri);
            generated.properties.insert(
                iri.clone(),
                PropertyDef {
                    iri: iri.clone(),
                    local_name: local_name.clone(),
                    namespace: ns.to_string(),
                    source_ontology: source_label.clone(),
                    label: labels.get(iri).cloned().unwrap_or(local_name),
                    description: comments.get(iri).cloned().unwrap_or_default(),
                    is_object_property: is_obj,
                    domains: domains
                        .get(iri)
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default(),
                    ranges: ranges
                        .get(iri)
                        .map(|s| s.iter().cloned().collect())
                        .unwrap_or_default(),
                    deprecated: deprecated.contains(iri),
                },
            );
        }
    }

    for (iri, rdf_types) in &types {
        if !rdf_types.contains(OWL_NAMED_INDIVIDUAL) {
            continue;
        }
        let ns = namespace_of(iri);
        if ns != "codes" && ns != "cargo" && ns != "api" {
            continue;
        }
        for t in rdf_types {
            if t == OWL_NAMED_INDIVIDUAL {
                continue;
            }
            let code = local_name_of(iri);
            let list_key = local_name_of(t);
            generated
                .code_lists
                .entry(list_key)
                .or_default()
                .push(CodeListValue {
                    iri: iri.clone(),
                    code: code.clone(),
                    label: labels.get(iri).cloned().unwrap_or(code),
                    description: comments.get(iri).cloned().unwrap_or_default(),
                    code_list_class: t.clone(),
                });
        }
    }

    let safe_id = release_id.replace('-', "_");
    let out_path = out_dir.join(format!("ontology_{safe_id}.json"));
    let json = serde_json::to_string(&generated).expect("Failed to serialize generated ontology");
    fs::write(&out_path, json).expect("Failed to write generated ontology JSON");
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ont_root = manifest_dir.join("../../ontologies");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    let releases = [
        ("2026-07", "3.3.0", "2.3.0"),
        ("2025-07", "3.2.0", "2.2.0"),
        ("2024-12", "3.1.0", "2.1.0"),
        ("2023-12", "3.0.0", "2.0.0"),
    ];

    for (release_id, cargo_v, api_v) in releases {
        build_release(&ont_root, &out_dir, release_id, cargo_v, api_v);
    }
}
