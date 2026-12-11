use oxrdf::{SubjectRef, TermRef};
use oxttl::TurtleParser;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Cursor;
use std::sync::OnceLock;
use uuid::Uuid;

pub const CARGO_NS: &str = "https://onerecord.iata.org/ns/cargo#";
pub const API_NS: &str = "https://onerecord.iata.org/ns/api#";
pub const CODE_LISTS_NS: &str = "https://onerecord.iata.org/ns/code-lists/";
pub const XSD_NS: &str = "http://www.w3.org/2001/XMLSchema#";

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
const CARGO_LOGISTICS_OBJECT: &str = "https://onerecord.iata.org/ns/cargo#LogisticsObject";
const CARGO_LOGISTICS_EVENT: &str = "https://onerecord.iata.org/ns/cargo#LogisticsEvent";

/// Built-in IATA ONE Record ontology release versions (latest + historic).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum OntologyVersion {
    #[serde(rename = "2026-07")]
    V2026_07,
    #[serde(rename = "2025-07")]
    V2025_07,
    #[serde(rename = "2024-12")]
    V2024_12,
    #[serde(rename = "2023-12")]
    V2023_12,
}

impl Default for OntologyVersion {
    fn default() -> Self {
        Self::V2026_07
    }
}

impl OntologyVersion {
    pub const ALL: [Self; 4] = [
        Self::V2026_07,
        Self::V2025_07,
        Self::V2024_12,
        Self::V2023_12,
    ];

    pub fn id(self) -> &'static str {
        match self {
            Self::V2026_07 => "2026-07",
            Self::V2025_07 => "2025-07",
            Self::V2024_12 => "2024-12",
            Self::V2023_12 => "2023-12",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::V2026_07 => "ONE Record 2026-07 (Cargo 3.3.0 / API 2.3.0) [Default]",
            Self::V2025_07 => "ONE Record 2025-07 (Cargo 3.2.0 / API 2.2.0)",
            Self::V2024_12 => "ONE Record 2024-12 (Cargo 3.1.0 / API 2.1.0)",
            Self::V2023_12 => "ONE Record 2023-12 (Cargo 3.0.0 / API 2.0.0)",
        }
    }
}

/// User-supplied custom extension ontology (e.g. internal airline/forwarder TTL extending ONE Record).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomOntologySource {
    pub id: Uuid,
    pub name: String,
    pub namespace_prefix: String,
    #[serde(default)]
    pub source_url: Option<String>,
    pub ttl_content: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClassDef {
    pub iri: String,
    pub local_name: String,
    pub namespace: String,
    #[serde(default)]
    pub source_ontology: String,
    pub label: String,
    pub description: String,
    pub superclasses: Vec<String>,
    pub is_logistics_object: bool,
    pub is_logistics_event: bool,
    pub is_embedded_object: bool,
    pub is_code_list: bool,
    pub deprecated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PropertyDef {
    pub iri: String,
    pub local_name: String,
    pub namespace: String,
    #[serde(default)]
    pub source_ontology: String,
    pub label: String,
    pub description: String,
    pub is_object_property: bool,
    pub domains: Vec<String>,
    pub ranges: Vec<String>,
    pub deprecated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CodeListValue {
    pub iri: String,
    pub code: String,
    pub label: String,
    pub description: String,
    pub code_list_class: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OntologyRegistry {
    #[serde(default)]
    pub release_id: String,
    pub cargo_version: String,
    pub api_version: String,
    #[serde(default)]
    pub active_sources: Vec<String>,
    pub classes: BTreeMap<String, ClassDef>,
    pub properties: BTreeMap<String, PropertyDef>,
    pub code_lists: BTreeMap<String, Vec<CodeListValue>>,
    /// Pre-sorted cache of concrete LogisticsObject class local names (O(1) UI lookup).
    #[serde(skip)]
    sorted_lo_class_names: Vec<String>,
}

static REG_2026_07: OnceLock<OntologyRegistry> = OnceLock::new();
static REG_2025_07: OnceLock<OntologyRegistry> = OnceLock::new();
static REG_2024_12: OnceLock<OntologyRegistry> = OnceLock::new();
static REG_2023_12: OnceLock<OntologyRegistry> = OnceLock::new();

impl OntologyRegistry {
    /// Returns the default (latest 2026-07) built-in ONE Record ontology.
    pub fn global() -> &'static Self {
        Self::for_version(OntologyVersion::V2026_07)
    }

    /// Returns a specific historic or current built-in ONE Record ontology release.
    pub fn for_version(version: OntologyVersion) -> &'static Self {
        match version {
            OntologyVersion::V2026_07 => REG_2026_07.get_or_init(|| {
                let mut r: Self = serde_json::from_str(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/ontology_2026_07.json"
                )))
                .expect("Embedded 2026-07 ontology JSON must be valid");
                r.active_sources = vec!["ONE Record 2026-07".into()];
                r
            }),
            OntologyVersion::V2025_07 => REG_2025_07.get_or_init(|| {
                let mut r: Self = serde_json::from_str(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/ontology_2025_07.json"
                )))
                .expect("Embedded 2025-07 ontology JSON must be valid");
                r.active_sources = vec!["ONE Record 2025-07".into()];
                r
            }),
            OntologyVersion::V2024_12 => REG_2024_12.get_or_init(|| {
                let mut r: Self = serde_json::from_str(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/ontology_2024_12.json"
                )))
                .expect("Embedded 2024-12 ontology JSON must be valid");
                r.active_sources = vec!["ONE Record 2024-12".into()];
                r
            }),
            OntologyVersion::V2023_12 => REG_2023_12.get_or_init(|| {
                let mut r: Self = serde_json::from_str(include_str!(concat!(
                    env!("OUT_DIR"),
                    "/ontology_2023_12.json"
                )))
                .expect("Embedded 2023-12 ontology JSON must be valid");
                r.active_sources = vec!["ONE Record 2023-12".into()];
                r
            }),
        }
    }

    /// Compose multiple selected ONE Record versions AND custom extension `.ttl` ontologies
    /// into a single unified `OntologyRegistry`!
    pub fn compose(
        versions: &[OntologyVersion],
        custom_sources: &[CustomOntologySource],
    ) -> Self {
        let effective_versions = if versions.is_empty() {
            &[OntologyVersion::V2026_07][..]
        } else {
            versions
        };

        let mut merged = Self::default();
        // Merge oldest -> newest so newer definitions take precedence when multiple versions are active
        let mut sorted = effective_versions.to_vec();
        sorted.sort();
        sorted.reverse();

        for ver in sorted {
            let src = Self::for_version(ver);
            merged.merge_from(src);
        }

        // Overlay custom internal extension ontologies on top
        for custom in custom_sources.iter().filter(|c| c.enabled) {
            if let Ok(parsed) =
                Self::parse_turtle_str(&custom.name, &custom.namespace_prefix, &custom.ttl_content)
            {
                merged.merge_from(&parsed);
            }
        }

        merged.rebuild_caches();
        merged
    }

    pub fn rebuild_caches(&mut self) {
        let mut names: Vec<String> = self
            .classes
            .values()
            .filter(|c| c.is_logistics_object && !c.deprecated)
            .map(|c| c.local_name.clone())
            .collect();
        names.sort();
        names.dedup();
        self.sorted_lo_class_names = names;
    }

    /// O(1) pre-sorted slice of concrete LogisticsObject class names.
    pub fn sorted_logistics_object_class_names(&self) -> &[String] {
        &self.sorted_lo_class_names
    }

    /// Merge another ontology into `self` (extensions add new classes/properties or enrich existing ones).
    pub fn merge_from(&mut self, other: &Self) {
        if !other.release_id.is_empty() {
            self.release_id = other.release_id.clone();
        }
        if !other.cargo_version.is_empty() {
            self.cargo_version = other.cargo_version.clone();
        }
        if !other.api_version.is_empty() {
            self.api_version = other.api_version.clone();
        }
        for s in &other.active_sources {
            if !self.active_sources.contains(s) {
                self.active_sources.push(s.clone());
            }
        }
        for (k, v) in &other.classes {
            self.classes.insert(k.clone(), v.clone());
        }
        for (k, v) in &other.properties {
            self.properties.insert(k.clone(), v.clone());
        }
        for (k, v) in &other.code_lists {
            self.code_lists.insert(k.clone(), v.clone());
        }
    }

    /// Parse an arbitrary Turtle (`.ttl`) custom extension ontology at runtime (works on Native & WASM!).
    pub fn parse_turtle_str(
        source_name: &str,
        namespace_prefix: &str,
        ttl: &str,
    ) -> Result<Self, String> {
        let mut types: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut superclasses: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut domains: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut ranges: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut labels: BTreeMap<String, String> = BTreeMap::new();
        let mut comments: BTreeMap<String, String> = BTreeMap::new();
        let mut deprecated: BTreeSet<String> = BTreeSet::new();

        let parser = TurtleParser::new().for_reader(Cursor::new(ttl.as_bytes()));
        for res in parser {
            let triple = res.map_err(|e| e.to_string())?;
            let SubjectRef::NamedNode(subj) = triple.subject.as_ref() else {
                continue;
            };
            let s = subj.as_str().to_string();
            match triple.predicate.as_str() {
                RDF_TYPE => {
                    if let TermRef::NamedNode(o) = triple.object.as_ref() {
                        types.entry(s).or_default().insert(o.as_str().to_string());
                    }
                }
                RDFS_SUBCLASS_OF => {
                    if let TermRef::NamedNode(o) = triple.object.as_ref() {
                        superclasses
                            .entry(s)
                            .or_default()
                            .insert(o.as_str().to_string());
                    }
                }
                RDFS_DOMAIN => {
                    if let TermRef::NamedNode(o) = triple.object.as_ref() {
                        domains.entry(s).or_default().insert(o.as_str().to_string());
                    }
                }
                RDFS_RANGE => {
                    if let TermRef::NamedNode(o) = triple.object.as_ref() {
                        ranges.entry(s).or_default().insert(o.as_str().to_string());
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

        let mut reg = Self {
            active_sources: vec![source_name.to_string()],
            ..Default::default()
        };

        let ns = if namespace_prefix.is_empty() {
            "custom"
        } else {
            namespace_prefix
        };

        for (iri, rdf_types) in &types {
            let local_name = local_name_of(iri);
            if rdf_types.contains(OWL_CLASS) {
                let supers: Vec<String> = superclasses
                    .get(iri)
                    .map(|s| s.iter().cloned().collect())
                    .unwrap_or_default();
                let is_lo = supers.iter().any(|p| p == CARGO_LOGISTICS_OBJECT || p.contains("LogisticsObject"));
                let is_le = supers.iter().any(|p| p == CARGO_LOGISTICS_EVENT || p.contains("LogisticsEvent"));
                reg.classes.insert(
                    iri.clone(),
                    ClassDef {
                        iri: iri.clone(),
                        local_name: local_name.clone(),
                        namespace: ns.to_string(),
                        source_ontology: source_name.to_string(),
                        label: labels
                            .get(iri)
                            .cloned()
                            .unwrap_or_else(|| local_name.clone()),
                        description: comments.get(iri).cloned().unwrap_or_default(),
                        superclasses: supers,
                        is_logistics_object: is_lo,
                        is_logistics_event: is_le,
                        is_embedded_object: !is_lo && !is_le,
                        is_code_list: false,
                        deprecated: deprecated.contains(iri),
                    },
                );
            }
            let is_obj = rdf_types.contains(OWL_OBJECT_PROPERTY);
            let is_data = rdf_types.contains(OWL_DATATYPE_PROPERTY);
            if is_obj || is_data {
                reg.properties.insert(
                    iri.clone(),
                    PropertyDef {
                        iri: iri.clone(),
                        local_name: local_name.clone(),
                        namespace: ns.to_string(),
                        source_ontology: source_name.to_string(),
                        label: labels
                            .get(iri)
                            .cloned()
                            .unwrap_or_else(|| local_name.clone()),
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

        Ok(reg)
    }

    /// Returns all concrete LogisticsObject classes (from ONE Record + custom extensions), sorted.
    pub fn logistics_object_classes(&self) -> Vec<&ClassDef> {
        let mut list: Vec<_> = self
            .classes
            .values()
            .filter(|c| c.is_logistics_object && !c.deprecated)
            .collect();
        list.sort_by(|a, b| a.local_name.cmp(&b.local_name));
        list
    }

    /// Returns all EmbeddedObject classes.
    pub fn embedded_object_classes(&self) -> Vec<&ClassDef> {
        let mut list: Vec<_> = self
            .classes
            .values()
            .filter(|c| c.is_embedded_object && !c.deprecated)
            .collect();
        list.sort_by(|a, b| a.local_name.cmp(&b.local_name));
        list
    }

    /// Look up a class by full IRI, prefixed name (`cargo:Shipment`), or local name (`Shipment`).
    pub fn find_class(&self, name_or_iri: &str) -> Option<&ClassDef> {
        if let Some(c) = self.classes.get(name_or_iri) {
            return Some(c);
        }
        if let Some(local) = name_or_iri.strip_prefix("cargo:") {
            return self.classes.get(&format!("{CARGO_NS}{local}"));
        }
        if let Some(local) = name_or_iri.strip_prefix("api:") {
            return self.classes.get(&format!("{API_NS}{local}"));
        }
        let local = local_name_of(name_or_iri);
        self.classes
            .get(&format!("{CARGO_NS}{local}"))
            .or_else(|| self.classes.get(&format!("{API_NS}{local}")))
            .or_else(|| self.classes.values().find(|c| c.local_name == local))
    }

    /// Look up a property by full IRI, prefixed name, or local name (including custom extensions).
    pub fn find_property(&self, name_or_iri: &str) -> Option<&PropertyDef> {
        if let Some(p) = self.properties.get(name_or_iri) {
            return Some(p);
        }
        if let Some(local) = name_or_iri.strip_prefix("cargo:") {
            return self.properties.get(&format!("{CARGO_NS}{local}"));
        }
        if let Some(local) = name_or_iri.strip_prefix("api:") {
            return self.properties.get(&format!("{API_NS}{local}"));
        }
        let local = local_name_of(name_or_iri);
        self.properties
            .get(&format!("{CARGO_NS}{local}"))
            .or_else(|| self.properties.get(&format!("{API_NS}{local}")))
            .or_else(|| self.properties.values().find(|p| p.local_name == local))
    }

    pub fn ancestor_iris(&self, class_iri: &str) -> HashSet<String> {
        let mut visited = HashSet::new();
        let mut stack = vec![class_iri.to_string()];
        while let Some(curr) = stack.pop() {
            if !visited.insert(curr.clone()) {
                continue;
            }
            if let Some(def) = self.classes.get(&curr) {
                for parent in &def.superclasses {
                    stack.push(parent.clone());
                }
            }
        }
        visited
    }

    pub fn properties_for_class(&self, class_name_or_iri: &str) -> Vec<&PropertyDef> {
        let Some(class_def) = self.find_class(class_name_or_iri) else {
            return Vec::new();
        };
        let ancestors = self.ancestor_iris(&class_def.iri);
        let mut props: Vec<_> = self
            .properties
            .values()
            .filter(|p| {
                !p.deprecated
                    && (p.domains.is_empty()
                        || p.domains.iter().any(|d| ancestors.contains(d)))
            })
            .collect();
        props.sort_by(|a, b| a.local_name.cmp(&b.local_name));
        props
    }

    pub fn code_list_values(&self, list_name: &str) -> &[CodeListValue] {
        self.code_lists
            .get(list_name)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

fn local_name_of(iri: &str) -> String {
    iri.rsplit_once('#')
        .or_else(|| iri.rsplit_once('/'))
        .map(|(_, t)| t.to_string())
        .unwrap_or_else(|| iri.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_all_historic_one_record_versions() {
        for ver in OntologyVersion::ALL {
            let reg = OntologyRegistry::for_version(ver);
            assert!(
                reg.classes.len() > 80,
                "{:?} should have >80 classes, got {}",
                ver,
                reg.classes.len()
            );
            assert!(reg.find_class("Shipment").is_some());
        }
        assert!(
            OntologyRegistry::for_version(OntologyVersion::V2026_07)
                .find_class("StatusUpdateEvent")
                .is_some()
        );
    }

    #[test]
    fn composes_one_record_with_custom_extension_ontology() {
        let custom_ttl = r#"
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix cargo: <https://onerecord.iata.org/ns/cargo#> .
@prefix corp: <https://corp.example.org/ns/cargo-ext#> .

corp:ColdChainSensor rdf:type owl:Class ;
    rdfs:subClassOf cargo:LogisticsObject ;
    rdfs:label "ColdChainSensor" ;
    rdfs:comment "Internal airline IoT cold-chain sensor" .

corp:internalTrackingCode rdf:type owl:DatatypeProperty ;
    rdfs:domain cargo:Shipment ;
    rdfs:range xsd:string ;
    rdfs:label "internalTrackingCode" ;
    rdfs:comment "Airline internal tracking code extension" .
"#;

        let custom = CustomOntologySource {
            id: Uuid::new_v4(),
            name: "Airline Internal Extension".into(),
            namespace_prefix: "corp".into(),
            source_url: None,
            ttl_content: custom_ttl.into(),
            enabled: true,
        };

        let composed = OntologyRegistry::compose(&[OntologyVersion::V2026_07], &[custom]);
        // Official ONE Record 2026-07 class still present
        assert!(composed.find_class("StatusUpdateEvent").is_some());
        // Custom extension class & property merged in!
        let sensor = composed.find_class("ColdChainSensor").unwrap();
        assert!(sensor.is_logistics_object);
        assert_eq!(sensor.source_ontology, "Airline Internal Extension");

        let prop = composed.find_property("internalTrackingCode").unwrap();
        assert_eq!(prop.source_ontology, "Airline Internal Extension");
        // Appears in properties_for_class("Shipment")!
        assert!(
            composed
                .properties_for_class("Shipment")
                .iter()
                .any(|p| p.local_name == "internalTrackingCode")
        );
    }
}
