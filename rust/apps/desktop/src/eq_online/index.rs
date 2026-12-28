//! Reduced OPRA index, search, device matching and correction conversion.
use super::search::{fold_alnum, rank};
use nf_headphone::eq_file::{self, EqImport};
use nf_profile::HeadphoneCorrection;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

const MAX_HITS: usize = 50;
const MIN_MATCH_CHARS: usize = 5;
const SOURCE_LABEL: &str = "OPRA";

/// Headphone form factor as the UI names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HeadphoneKind {
    OverEar,
    InEar,
    OnEar,
    Earbuds,
    Other,
}

impl HeadphoneKind {
    pub fn from_subtype(subtype: &str) -> Self {
        match subtype {
            "over_the_ear" => Self::OverEar,
            "in_ear" => Self::InEar,
            "on_ear" => Self::OnEar,
            "earbuds" => Self::Earbuds,
            _ => Self::Other,
        }
    }
}

/// A parametric band type Neutrafi can play exactly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BandKind {
    PeakDip,
    LowShelf,
    HighShelf,
}

impl BandKind {
    pub fn from_raw(kind: &str) -> Option<Self> {
        match kind {
            "peak_dip" => Some(Self::PeakDip),
            "low_shelf" => Some(Self::LowShelf),
            "high_shelf" => Some(Self::HighShelf),
            _ => None,
        }
    }

    fn apo_code(self) -> &'static str {
        match self {
            Self::PeakDip => "PK",
            Self::LowShelf => "LSC",
            Self::HighShelf => "HSC",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Band {
    pub kind: BandKind,
    pub frequency: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionData {
    pub id: String,
    pub author: String,
    pub details: String,
    pub link: Option<String>,
    pub preamp_db: f32,
    pub bands: Vec<Band>,
}

#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Product {
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub kind: HeadphoneKind,
    pub corrections: Vec<CorrectionData>,
}

/// The reduced database saved in the cache.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Index {
    pub products: Vec<Product>,
}

/// One headphone hit in a search or device match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    pub id: String,
    pub vendor: String,
    pub model: String,
    pub kind: HeadphoneKind,
    pub corrections: usize,
}

/// One correction for a headphone.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionItem {
    pub id: String,
    pub author: String,
    pub details: String,
    pub link: Option<String>,
    pub correction: HeadphoneCorrection,
    pub preview: EqImport,
}

/// The parsed index prepared for fast searches.
pub struct Loaded {
    pub index: Index,
    /// "vendor model" of each product, what a search ranks.
    names: Vec<String>,
    /// Folded model name of each product, what a device match looks for.
    model_keys: Vec<String>,
}

impl Loaded {
    pub fn new(index: Index) -> Self {
        let names = index
            .products
            .iter()
            .map(|product| format!("{} {}", product.vendor, product.model))
            .collect();
        let model_keys = index
            .products
            .iter()
            .map(|product| fold_alnum(&product.model))
            .collect();
        Self {
            index,
            names,
            model_keys,
        }
    }

    pub fn search(&self, query: &str) -> Vec<Hit> {
        rank(&self.names, query, MAX_HITS)
            .into_iter()
            .filter_map(|position| self.index.products.get(position).map(Product::hit))
            .collect()
    }

    pub fn match_device(&self, device_name: &str) -> Option<Hit> {
        let device = fold_alnum(device_name);
        let mut best: Option<(usize, usize)> = None;
        let mut tied = false;
        for (position, key) in self.model_keys.iter().enumerate() {
            let length = key.chars().count();
            if length < MIN_MATCH_CHARS || !device.contains(key) {
                continue;
            }
            match best {
                Some((best_length, _)) if length > best_length => {
                    best = Some((length, position));
                    tied = false;
                }
                Some((best_length, current)) if length == best_length && current != position => {
                    tied = true;
                }
                Some(_) => {}
                None => best = Some((length, position)),
            }
        }
        if tied {
            return None;
        }
        best.and_then(|(_, position)| self.index.products.get(position).map(Product::hit))
    }

    /// The link of one correction: `None` when the list does not hold it.
    pub fn link(&self, correction_id: &str) -> Option<Option<String>> {
        self.index
            .products
            .iter()
            .flat_map(|product| &product.corrections)
            .find(|correction| correction.id == correction_id)
            .map(|correction| correction.link.clone())
    }

    /// The corrections of one headphone, best suggestion first, or `None`
    /// when the list does not hold it.
    pub fn corrections(&self, headphone_id: &str) -> Option<Vec<CorrectionItem>> {
        let product = self
            .index
            .products
            .iter()
            .find(|product| product.id == headphone_id)?;
        let mut entries: Vec<_> = product.corrections.iter().collect();
        entries.sort_by_cached_key(|correction| {
            (
                suggestion_group(correction),
                graphic_or_band_eq(&correction.details),
                correction.details.to_lowercase(),
                correction.id.clone(),
            )
        });
        Some(
            entries
                .into_iter()
                .filter_map(|correction| convert(product, correction))
                .collect(),
        )
    }
}

impl Product {
    fn hit(&self) -> Hit {
        Hit {
            id: self.id.clone(),
            vendor: self.vendor.clone(),
            model: self.model.clone(),
            kind: self.kind,
            corrections: self.corrections.len(),
        }
    }
}

fn suggestion_group(correction: &CorrectionData) -> u8 {
    match (correction.author.as_str(), correction.details.as_str()) {
        ("oratory1990", "Harman Target") => 0,
        ("oratory1990", _) => 1,
        ("AutoEQ", "Measured by oratory1990") => 2,
        ("AutoEQ", "Measured by crinacle") => 3,
        _ => 4,
    }
}

fn graphic_or_band_eq(details: &str) -> bool {
    let lower = details.to_lowercase();
    lower.contains("graphic") || (lower.contains("band") && lower.contains("eq"))
}

/// Write an OPRA correction as AutoEQ ParametricEQ text.
fn to_autoeq(correction: &CorrectionData) -> String {
    let mut text = String::new();
    let _ = writeln!(
        text,
        "Preamp: {} dB",
        nf_apo::format_number(correction.preamp_db)
    );
    for (index, band) in correction.bands.iter().enumerate() {
        let _ = writeln!(
            text,
            "Filter {}: ON {} Fc {} Hz Gain {} dB Q {}",
            index + 1,
            band.kind.apo_code(),
            nf_apo::format_number(band.frequency),
            nf_apo::format_number(band.gain_db),
            nf_apo::format_number(band.q)
        );
    }
    text
}

/// The text and correction of an entry, or `None` when the headphone parser
/// refuses it (too many filters, a gain or preamp outside the limits). An
/// entry is never played with a filter left out.
pub fn playable(data: &CorrectionData, model_name: &str) -> Option<(String, HeadphoneCorrection)> {
    let text = to_autoeq(data);
    let source = format!("{} · {SOURCE_LABEL}", data.author);
    let sha256 = nf_headphone::sha256_hex(text.as_bytes());
    // The kind matters only for a raw measurement, which this text never is.
    let kind = nf_target::HeadphoneKind::default();
    let correction = nf_headphone::import_text(&text, model_name, &source, &sha256, kind).ok()?;
    Some((text, correction))
}

fn convert(product: &Product, data: &CorrectionData) -> Option<CorrectionItem> {
    let model_name = format!("{} {}", product.vendor, product.model);
    let (text, correction) = playable(data, &model_name)?;
    let mut preview = eq_file::import_eq_text(&text, &format!("{model_name}.txt")).ok()?;
    preview.correction = Some(correction.clone());
    preview.correction_error = None;
    Some(CorrectionItem {
        id: data.id.clone(),
        author: data.author.clone(),
        details: data.details.clone(),
        link: data.link.clone(),
        correction,
        preview,
    })
}
