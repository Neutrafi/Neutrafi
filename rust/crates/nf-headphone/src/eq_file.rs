//! EQ files for the Sound tab: format detection, import preview and export.
//!
//! The format is detected from the text, never from the file name:
//!
//! * Equalizer APO config: any APO command set (Channel, Include, …). Valid
//!   directives the engine cannot run are reported as skipped lines.
//! * REW filter settings: the `Filter Settings file` / `Room EQ V…` export.
//!   Its header is metadata and is ignored; `Filter N: ON None` slots are empty.
//! * AutoEQ ParametricEQ: only `Preamp` and numbered `Filter N:` lines.
//! * GraphicEQ (AutoEQ, Wavelet): only `GraphicEQ` and `Preamp` lines.
//! * CSV/text response table: `frequency,gain` rows, or a headphone measurement
//!   with a `raw` column, which becomes the correction made from it. Named
//!   multi-column tables such as an AutoEQ result `.csv` read their first
//!   `frequency` column and their `raw` column.
//!
//! JSON (for example eqMac) and INI-style (for example Peace `.peace`) presets
//! are recognised and refused as not supported yet: their layouts are not
//! publicly documented, and guessing would import the wrong sound.

use crate::{
    import_text, parametric_correction, read_table, sha256_hex, strip_comment, ImportError,
};
use nf_apo::{format_number, SkippedLine};
use nf_eq::{Channel, EqEngine, FilterKind, GlobalEq, MAX_PARAMETRIC_BANDS};
use nf_profile::HeadphoneCorrection;
use nf_target::HeadphoneKind;
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;

/// A supported EQ file format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqFileFormat {
    Apo,
    Rew,
    AutoEq,
    GraphicEq,
    Csv,
}

impl EqFileFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Apo => "Equalizer APO config",
            Self::Rew => "REW filter settings",
            Self::AutoEq => "AutoEQ ParametricEQ",
            Self::GraphicEq => "GraphicEQ",
            Self::Csv => "Frequency / gain table",
        }
    }
}

/// What an EQ file becomes, shown in the import sheet before anything changes.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EqImport {
    pub format: EqFileFormat,
    pub format_label: String,
    pub sha256: String,
    /// The file is a raw measurement of a headphone.
    pub measured: bool,
    /// The file as an EQ. `parametric.bands` holds every filter, even past
    /// the budget; `over_budget` says when it does not fit.
    pub eq: GlobalEq,
    /// Filters in the file, with those that become graphic bands again.
    pub filter_count: usize,
    /// GraphicEQ or table points (mapped onto the 10 graphic bands for EQ).
    pub point_count: usize,
    pub max_filters: usize,
    pub over_budget: bool,
    pub skipped: Vec<SkippedLine>,
    /// Lines used with another value than the file gives.
    pub changed: Vec<SkippedLine>,
    /// The same file as a headphone correction, when it fits the correction
    /// caps; otherwise `correction_error` says why not.
    pub correction: Option<HeadphoneCorrection>,
    pub correction_error: Option<String>,
}

/// Detect the format of an EQ file from its content.
pub fn detect_eq_format(text: &str) -> Result<EqFileFormat, ImportError> {
    let lines: Vec<&str> = text
        .lines()
        .map(|raw| strip_comment(raw).trim())
        .filter(|line| !line.is_empty())
        .collect();
    let Some(first) = lines.first() else {
        if text
            .lines()
            .any(|raw| raw.trim() == "# Flat / no active EQ")
        {
            return Ok(EqFileFormat::Apo);
        }
        return Err(ImportError::Message("the file is empty".to_string()));
    };
    let ini_section = first.len() > 2
        && first.starts_with('[')
        && first.ends_with(']')
        && first[1..first.len() - 1]
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == ' ' || ch == '_' || ch == '-');
    if ini_section {
        return Err(ImportError::Message(
            "INI-style presets (for example Peace .peace files) are not supported yet".to_string(),
        ));
    }
    if first.starts_with('{') || first.starts_with('[') {
        let message = if text.contains("neutrafi.profile") {
            "this is a Neutrafi profile, not an EQ file; import it from the profile menu"
        } else {
            "JSON presets (for example from eqMac) are not supported yet"
        };
        return Err(ImportError::Message(message.to_string()));
    }
    if lines.iter().any(|line| {
        line.eq_ignore_ascii_case("filter settings file")
            || line.to_ascii_lowercase().starts_with("room eq v")
    }) {
        return Ok(EqFileFormat::Rew);
    }

    let (mut graphic, mut filters, mut numbered, mut preamp, mut other, mut csv) =
        (false, false, true, false, false, false);
    for line in &lines {
        match line.split_once(':') {
            Some((command, _)) => {
                let command = command.trim().to_ascii_lowercase();
                if command == "graphiceq" {
                    graphic = true;
                } else if command == "filter" || command.starts_with("filter ") {
                    filters = true;
                    numbered &= command != "filter";
                } else if command == "preamp" {
                    preamp = true;
                } else {
                    other = true;
                }
            }
            None => csv |= crate::looks_like_csv_row(line),
        }
    }
    if graphic && !filters && !other {
        Ok(EqFileFormat::GraphicEq)
    } else if filters && numbered && !graphic && !other {
        Ok(EqFileFormat::AutoEq)
    } else if filters || graphic || other {
        Ok(EqFileFormat::Apo)
    } else if csv {
        Ok(EqFileFormat::Csv)
    } else if preamp {
        if nf_apo::parse(text).is_ok_and(|eq| eq.is_flat()) {
            Ok(EqFileFormat::AutoEq)
        } else {
            Err(ImportError::Message(
                "file contains only a Preamp line; expected filters or values".to_string(),
            ))
        }
    } else {
        Err(ImportError::Message(
            "unrecognised file: expected an Equalizer APO, REW, AutoEQ, GraphicEQ or CSV/text \
             response table"
                .to_string(),
        ))
    }
}

/// Parse an EQ file for the import sheet. `source` is the file name (or a
/// label for pasted text); the SHA-256 covers the text exactly as given.
pub fn import_eq_text(text: &str, source: &str) -> Result<EqImport, ImportError> {
    import_eq_text_with_kind(text, source, HeadphoneKind::default())
}

/// Parse an EQ file, using `kind` for a raw headphone measurement. Other files
/// ignore `kind`.
pub fn import_eq_text_with_kind(
    text: &str,
    source: &str,
    kind: HeadphoneKind,
) -> Result<EqImport, ImportError> {
    let sha256 = sha256_hex(text.as_bytes());
    let text = nf_apo::strip_mark(text);
    let format = detect_eq_format(text)?;
    let model_name = source
        .rsplit_once('.')
        .map_or(source, |(stem, _)| stem)
        .trim();
    let model_name = if model_name.is_empty() {
        "Imported EQ"
    } else {
        model_name
    };

    let mut changed = Vec::new();
    let mut graphic_filters = 0;
    let mut format_label = format.label();
    let mut measured = false;
    let (eq, filter_lines, point_count, skipped, correction) = if format == EqFileFormat::Csv {
        let table = read_table(text, kind)?;
        let points = table.points;
        measured = table.measured;
        if measured {
            format_label = "Headphone measurement";
        }
        let curve: Vec<(f32, f32)> = points.iter().map(|point| (point.hz, point.db)).collect();
        let mut eq = flat_eq();
        eq.graphic.bands_db = nf_apo::graphic_bands_from_points(&curve);
        let correction = import_text(text, model_name, source, &sha256, kind);
        (eq, Vec::new(), points.len(), Vec::new(), correction)
    } else {
        let mut report = if format == EqFileFormat::Rew {
            nf_apo::parse_report(&without_rew_header(text))?
        } else {
            nf_apo::parse_report(text)?
        };
        // Our own flat exports hold no filters. A file whose lines were all
        // skipped is not one of them.
        let flat = report.eq.is_flat() && report.skipped.is_empty();
        if report.filter_lines.is_empty() && report.graphic_points == 0 && !flat {
            return Err(ImportError::Message(
                "found no filters or GraphicEQ in this file".to_string(),
            ));
        }
        let correction = if format == EqFileFormat::GraphicEq {
            import_text(text, model_name, source, &sha256, kind)
        } else {
            parametric_correction(&report, model_name, source, &sha256).and_then(|correction| {
                correction
                    .validate()
                    .map(|()| correction)
                    .map_err(Into::into)
            })
        };
        if report.preamp_db != report.eq.preamp_db {
            changed.push(SkippedLine {
                line: report.preamp_line,
                command: "Preamp".to_string(),
                reason: format!(
                    "{} dB is out of range; {} dB is used",
                    format_number(report.preamp_db),
                    format_number(report.eq.preamp_db)
                ),
            });
        }
        // A correction is a list of filters; an EQ has graphic bands as well.
        graphic_filters = report.restore_graphic_bands();
        (
            report.eq,
            report.filter_lines,
            report.graphic_points,
            report.skipped,
            correction,
        )
    };

    let (correction, correction_error) = match correction {
        Ok(correction) => (Some(correction), None),
        Err(error) => (None, Some(error.to_string())),
    };
    Ok(EqImport {
        format,
        format_label: format_label.to_string(),
        sha256,
        measured,
        over_budget: filter_lines.len() > MAX_PARAMETRIC_BANDS,
        filter_count: filter_lines.len() + graphic_filters,
        point_count,
        max_filters: MAX_PARAMETRIC_BANDS + graphic_filters,
        eq,
        skipped,
        changed,
        correction,
        correction_error,
    })
}

/// A REW export with its header blanked, so line numbers stay those of the file.
fn without_rew_header(text: &str) -> String {
    let mut in_header = true;
    let mut output = String::with_capacity(text.len());
    for line in text.lines() {
        in_header &= !strip_comment(line)
            .split_once(':')
            .is_some_and(|(command, _)| {
                let command = command.trim().to_ascii_lowercase();
                command == "filter" || command.starts_with("filter ")
            });
        if !in_header {
            output.push_str(line);
        }
        output.push('\n');
    }
    output
}

fn flat_eq() -> GlobalEq {
    let mut eq = GlobalEq::default();
    eq.parametric.bands.clear();
    eq.graphic.bands_db = vec![0.0; nf_eq::GRAPHIC_BAND_COUNT];
    eq
}

/// Formats the Export menu writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EqExportFormat {
    Apo,
    AutoEq,
    GraphicEq,
    Csv,
}

/// Write `eq` in `format`.
///
/// AutoEQ ParametricEQ lists the graphic bands as the peaking filters the
/// engine runs (Q 1). GraphicEQ and CSV sample the whole response, preamp
/// included, at 127 log-spaced points. The three single-curve formats have no
/// channels, so an EQ with left- or right-only bands must use Equalizer APO.
pub fn export_eq(eq: &GlobalEq, format: EqExportFormat) -> Result<String, ImportError> {
    if format != EqExportFormat::Apo
        && eq
            .parametric
            .bands
            .iter()
            .any(|band| band.channel != Channel::Both)
    {
        return Err(ImportError::Message(
            "this EQ has left- or right-only bands; export it as Equalizer APO to keep them"
                .to_string(),
        ));
    }
    let mut output = String::new();
    match format {
        EqExportFormat::Apo => output = nf_apo::export(eq),
        EqExportFormat::AutoEq => {
            let _ = writeln!(output, "Preamp: {} dB", format_number(eq.preamp_db));
            let mut number = 0;
            if eq.graphic.enabled {
                for (index, gain) in eq.graphic.bands_db.iter().enumerate() {
                    if gain.abs() > 0.0001 {
                        number += 1;
                        let _ = writeln!(
                            output,
                            "Filter {number}: ON PK Fc {} Hz Gain {} dB Q 1",
                            format_number(nf_eq::GRAPHIC_FREQUENCIES_HZ[index]),
                            format_number(*gain)
                        );
                    }
                }
            }
            if eq.parametric.enabled {
                for band in &eq.parametric.bands {
                    number += 1;
                    let code = match band.kind {
                        FilterKind::LowShelf => "LSC",
                        FilterKind::HighShelf => "HSC",
                        other => other.apo_code(),
                    };
                    let state = if band.enabled { "ON" } else { "OFF" };
                    let _ = write!(
                        output,
                        "Filter {number}: {state} {code} Fc {} Hz",
                        format_number(band.frequency_hz)
                    );
                    if band.kind.uses_gain() {
                        let _ = write!(output, " Gain {} dB", format_number(band.gain_db));
                    }
                    let _ = writeln!(output, " Q {}", format_number(band.q));
                }
            }
        }
        EqExportFormat::GraphicEq | EqExportFormat::Csv => {
            let engine = EqEngine::new(48_000, 2, eq.clone())
                .map_err(|error| ImportError::Message(error.to_string()))?;
            let points: Vec<(f32, f32)> = export_frequencies()
                .into_iter()
                .map(|hz| (hz, engine.response_db(hz)))
                .collect();
            if format == EqExportFormat::GraphicEq {
                let body: Vec<String> = points
                    .iter()
                    .map(|(hz, db)| format!("{hz} {db:.1}"))
                    .collect();
                let _ = writeln!(output, "GraphicEQ: {}", body.join("; "));
            } else {
                output.push_str("frequency,gain\n");
                for (hz, db) in points {
                    let _ = writeln!(output, "{hz},{db:.2}");
                }
            }
        }
    }
    Ok(output)
}

/// 127 log-spaced whole-hertz frequencies from 20 Hz to 20 kHz.
fn export_frequencies() -> Vec<f32> {
    let mut frequencies: Vec<f32> = Vec::with_capacity(127);
    for index in 0..127 {
        let hz = (20.0_f64 * 1_000.0_f64.powf(index as f64 / 126.0)).round() as f32;
        if frequencies.last().is_none_or(|last| hz > *last) {
            frequencies.push(hz);
        }
    }
    frequencies
}

#[cfg(test)]
mod tests;
