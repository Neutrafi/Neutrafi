//! Parse the OPRA JSON Lines database into the reduced index we save.
use super::index::{playable, Band, BandKind, CorrectionData, HeadphoneKind, Index, Product};
use super::search::fold_alnum;
use super::UNLISTED_AUTHORS;
use serde::Deserialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

#[derive(Deserialize)]
struct Envelope {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
    data: Option<Value>,
}

#[derive(Deserialize)]
struct RawVendor {
    name: String,
}

#[derive(Deserialize)]
struct RawProduct {
    name: String,
    subtype: String,
    vendor_id: String,
}

#[derive(Deserialize)]
struct RawEq {
    author: String,
    details: String,
    link: Option<String>,
    #[serde(rename = "type")]
    kind: String,
    /// Read only for parametric entries: other types may have another shape.
    parameters: Value,
    product_id: String,
}

#[derive(Deserialize)]
struct RawParameters {
    gain_db: f32,
    bands: Vec<RawBand>,
}

#[derive(Deserialize)]
struct RawBand {
    #[serde(rename = "type")]
    kind: String,
    frequency: f32,
    gain_db: Option<f32>,
    q: Option<f32>,
}

fn line_error(line: usize, message: impl std::fmt::Display) -> String {
    format!("line {line}: {message}")
}

fn required<T>(line: usize, value: Option<T>, what: &str) -> Result<T, String> {
    value.ok_or_else(|| line_error(line, format!("missing {what}")))
}

/// Parse the full OPRA database. One broken line fails the whole file.
pub fn parse_database(text: &str) -> Result<Index, String> {
    let mut vendors: HashMap<String, String> = HashMap::new();
    let mut products: Vec<(String, RawProduct)> = Vec::new();
    let mut product_ids: HashSet<String> = HashSet::new();
    let mut eqs: Vec<(String, CorrectionData)> = Vec::new();

    for (offset, line) in text.lines().enumerate() {
        let number = offset + 1;
        if line.trim().is_empty() {
            return Err(line_error(number, "empty line"));
        }
        let envelope: Envelope =
            serde_json::from_str(line).map_err(|error| line_error(number, error))?;
        match envelope.kind.as_str() {
            "vendor" => {
                let id = required(number, envelope.id, "id")?;
                let data: RawVendor =
                    serde_json::from_value(required(number, envelope.data, "data")?)
                        .map_err(|error| line_error(number, error))?;
                vendors.insert(id, data.name);
            }
            "product" => {
                let id = required(number, envelope.id, "id")?;
                let data: RawProduct =
                    serde_json::from_value(required(number, envelope.data, "data")?)
                        .map_err(|error| line_error(number, error))?;
                if product_ids.insert(id.clone()) {
                    products.push((id, data));
                }
            }
            "eq" => {
                let id = required(number, envelope.id, "id")?;
                let data: RawEq = serde_json::from_value(required(number, envelope.data, "data")?)
                    .map_err(|error| line_error(number, error))?;
                if UNLISTED_AUTHORS.contains(&data.author.as_str()) || data.kind != "parametric_eq"
                {
                    continue;
                }
                let parameters: RawParameters = serde_json::from_value(data.parameters)
                    .map_err(|error| line_error(number, error))?;
                let link = data.link.filter(|link| {
                    link.get(..8)
                        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("https://"))
                });
                if let Some(bands) = bands(parameters.bands) {
                    let correction = CorrectionData {
                        id,
                        author: data.author,
                        details: data.details,
                        link,
                        preamp_db: parameters.gain_db,
                        bands,
                    };
                    // Left out here, so that a search counts only what can be picked.
                    if playable(&correction, "OPRA").is_some() {
                        eqs.push((data.product_id, correction));
                    }
                }
            }
            _ => {}
        }
    }

    Ok(build_index(vendors, products, eqs))
}

/// All bands of an entry, or `None` when one of them is a filter Neutrafi
/// cannot play as written.
fn bands(raw: Vec<RawBand>) -> Option<Vec<Band>> {
    raw.into_iter()
        .map(|band| {
            Some(Band {
                kind: BandKind::from_raw(&band.kind)?,
                frequency: band.frequency,
                gain_db: band.gain_db?,
                q: band.q?,
            })
        })
        .collect()
}

fn build_index(
    vendors: HashMap<String, String>,
    products: Vec<(String, RawProduct)>,
    eqs: Vec<(String, CorrectionData)>,
) -> Index {
    let mut by_product: HashMap<String, Vec<CorrectionData>> = HashMap::new();
    for (product_id, correction) in eqs {
        by_product.entry(product_id).or_default().push(correction);
    }
    let mut merged: Vec<Product> = Vec::new();
    let mut merged_keys: HashMap<(String, String), (usize, usize)> = HashMap::new();
    for (product_id, raw) in products {
        let Some(corrections) = by_product.remove(&product_id) else {
            continue;
        };
        let Some(vendor) = vendors.get(&raw.vendor_id).cloned() else {
            continue;
        };
        let key = (raw.vendor_id, fold_alnum(&raw.name));
        let merged_slot = merged_keys.get(&key).copied();
        if let Some((position, max_count)) = merged_slot {
            let new_count = corrections.len();
            let existing = &mut merged[position];
            existing.corrections.extend(corrections);
            if new_count > max_count {
                existing.id = product_id;
                existing.model = raw.name;
                existing.kind = HeadphoneKind::from_subtype(&raw.subtype);
                merged_keys.insert(key, (position, new_count));
            }
        } else {
            let count = corrections.len();
            merged_keys.insert(key, (merged.len(), count));
            merged.push(Product {
                id: product_id,
                vendor,
                model: raw.name,
                kind: HeadphoneKind::from_subtype(&raw.subtype),
                corrections,
            });
        }
    }
    for product in &mut merged {
        drop_repeats(&mut product.corrections);
    }
    Index { products: merged }
}

/// Two spellings of one headphone often hold the same correction. One stays,
/// the one with a link if there is one.
fn drop_repeats(corrections: &mut Vec<CorrectionData>) {
    corrections.sort_by_key(|correction| correction.link.is_none());
    let mut kept: Vec<CorrectionData> = Vec::new();
    for correction in corrections.drain(..) {
        let repeated = kept.iter().any(|other| {
            (&other.author, &other.details) == (&correction.author, &correction.details)
                && other.preamp_db == correction.preamp_db
                && other.bands == correction.bands
        });
        if !repeated {
            kept.push(correction);
        }
    }
    *corrections = kept;
}

/// Parse a reduced index saved in the cache.
pub fn parse_reduced(text: &str) -> Result<Index, String> {
    serde_json::from_str(text).map_err(|error| format!("the saved list is not valid: {error}"))
}

/// Save the reduced index as compact JSON.
pub fn to_reduced(index: &Index) -> Result<String, String> {
    serde_json::to_string(index).map_err(|error| format!("could not write the saved list: {error}"))
}
