//! The format a Windows output runs in: which pairs of rate and sample the
//! driver takes, which pair a change picks, and how a failed write is undone.
//! The logic sits over [`Endpoint`], so a fake tests it on every system.

use crate::types::DeviceError;

/// The rates Neutrafi offers on Windows. Its effect builds filters up to
/// 384 kHz and passes sound through above that, so faster rates are left out.
pub const SHARED_FORMAT_RATES: [u32; 8] = [
    44_100, 48_000, 88_200, 96_000, 176_400, 192_000, 352_800, 384_000,
];

/// How one sample is stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sample {
    /// The bits that carry sound: the bit depth the user picks.
    pub bits: u16,
    /// The bits one sample takes.
    pub container: u16,
    pub float: bool,
}

const fn integer(bits: u16, container: u16) -> Sample {
    Sample {
        bits,
        container,
        float: false,
    }
}

pub(crate) const INT16: Sample = integer(16, 16);
pub(crate) const INT24_IN_32: Sample = integer(24, 32);
pub(crate) const INT24_PACKED: Sample = integer(24, 24);
pub(crate) const INT32: Sample = integer(32, 32);
pub(crate) const FLOAT32: Sample = Sample {
    bits: 32,
    container: 32,
    float: true,
};
/// In the order a change prefers them when the current one does not fit.
const SAMPLES: [Sample; 5] = [INT16, INT24_IN_32, INT24_PACKED, INT32, FLOAT32];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Pair {
    pub rate: u32,
    pub sample: Sample,
}

impl std::fmt::Display for Pair {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} Hz, {}-bit", self.rate, self.sample.bits)
    }
}

/// One output, as far as its format goes.
pub(crate) trait Endpoint {
    /// Both formats as Windows holds them, kept to put them back.
    type Saved;

    fn read(&self) -> Result<(Pair, Self::Saved), DeviceError>;

    /// Asks the driver. `Err` when it cannot be asked.
    fn accepts(&self, pair: Pair) -> Result<bool, DeviceError>;

    /// Writes `pair`; the channels stay those of `old`.
    fn write(&self, old: &Self::Saved, pair: Pair) -> Result<(), DeviceError>;

    fn restore(&self, old: &Self::Saved) -> Result<(), DeviceError>;

    /// What the driver itself says shared sound takes, when it says.
    fn shared(&self) -> Option<Vec<Pair>>;

    /// Whether Windows refused a change on this output.
    fn refused(&self) -> bool;

    /// Remembers a refusal until a device or driver changes.
    fn refuse(&self);
}

const REFUSED: &str = "Windows does not let apps change the format of this output.";
const ONE_FORMAT: &str =
    "The driver of this output offers Windows only one format, so it cannot be changed.";

/// The pairs `probe` found, unless there is nothing to change between them.
pub(crate) fn offer(
    endpoint: &impl Endpoint,
    probe: impl FnOnce() -> Result<Vec<Pair>, DeviceError>,
) -> Result<Vec<Pair>, DeviceError> {
    if endpoint.refused() {
        return Err(DeviceError::Unsupported(REFUSED.to_string()));
    }
    let offered = probe()?;
    if offered.len() == 1 {
        return Err(DeviceError::Unsupported(ONE_FORMAT.to_string()));
    }
    Ok(offered)
}

/// Every pair the driver takes. An empty list is an error: nothing is made up.
pub(crate) fn probe(endpoint: &impl Endpoint) -> Result<Vec<Pair>, DeviceError> {
    let shared = endpoint.shared();
    let mut offered = Vec::new();
    for rate in SHARED_FORMAT_RATES {
        for sample in SAMPLES {
            let pair = Pair { rate, sample };
            if shared
                .as_ref()
                .is_some_and(|shared| !shared.contains(&pair))
            {
                continue;
            }
            if endpoint.accepts(pair)? {
                offered.push(pair);
            }
        }
    }
    if offered.is_empty() {
        return Err(DeviceError::Unsupported(
            "Windows names no format this output takes, so Neutrafi cannot change it.".to_string(),
        ));
    }
    Ok(offered)
}

pub(crate) fn rates(offered: &[Pair]) -> Vec<f64> {
    let mut rates: Vec<u32> = offered.iter().map(|pair| pair.rate).collect();
    rates.sort_unstable();
    rates.dedup();
    rates.into_iter().map(f64::from).collect()
}

pub(crate) fn depths(offered: &[Pair]) -> Vec<u32> {
    let mut depths: Vec<u32> = offered
        .iter()
        .map(|pair| u32::from(pair.sample.bits))
        .collect();
    depths.sort_unstable();
    depths.dedup();
    depths
}

/// What the user changes. The other half of the pair stays when it can.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Want {
    Rate(u32),
    Bits(u32),
}

/// The offered pair with the wanted value that is nearest to `current`. On a
/// tie the higher value wins, so nothing is lost.
fn choose(offered: &[Pair], current: Pair, want: Want) -> Option<Pair> {
    let found = offered.iter().copied();
    match want {
        Want::Rate(rate) => found.filter(|pair| pair.rate == rate).min_by_key(|pair| {
            let bits = pair.sample.bits;
            (
                bits.abs_diff(current.sample.bits),
                bits < current.sample.bits,
                pair.sample != current.sample,
            )
        }),
        Want::Bits(bits) => found
            .filter(|pair| u32::from(pair.sample.bits) == bits)
            .min_by_key(|pair| {
                (
                    pair.rate.abs_diff(current.rate),
                    pair.rate < current.rate,
                    pair.sample != current.sample,
                )
            }),
    }
}

/// Changes the rate or the bit depth. A write that fails, or that reads back as
/// something else, is undone, and the output counts as refusing changes.
pub(crate) fn change(
    endpoint: &impl Endpoint,
    offered: &[Pair],
    want: Want,
) -> Result<(), DeviceError> {
    let (current, saved) = endpoint.read()?;
    let Some(pair) = choose(offered, current, want) else {
        let value = match want {
            Want::Rate(rate) => format!("{rate} Hz"),
            Want::Bits(bits) => format!("{bits}-bit"),
        };
        return Err(DeviceError::Invalid(format!(
            "this output does not offer {value}"
        )));
    };
    if pair == current {
        return Ok(());
    }
    let reads = |wanted: Pair| endpoint.read().map(|(found, _)| found == wanted);
    let written = endpoint.write(&saved, pair).and_then(|()| reads(pair));
    if matches!(written, Ok(true)) {
        return Ok(());
    }
    if let Err(error) = &written {
        tracing::warn!("could not set {pair}: {error}");
    }
    let back = endpoint.restore(&saved).and_then(|()| reads(current));
    let then = if matches!(back, Ok(true)) {
        endpoint.refuse();
        "The old format is back."
    } else {
        "Neutrafi could not put the old format back. Check it in the device's Sound settings (Advanced)."
    };
    Err(DeviceError::Unsupported(format!(
        "Windows did not take {pair}. {then}"
    )))
}

#[cfg(test)]
#[path = "shared_format/tests.rs"]
mod tests;
