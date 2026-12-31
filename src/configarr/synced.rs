//! When Configarr last synced each curator.
//!
//! The report Configarr writes holds its last run alone, and a curator it could not sync is
//! left out of it. So each report is taken in once and the last instant it synced each
//! instance is kept, beside the address the instance was reached at: a curator at another
//! address is another curator, which that sync did not reach.

use std::collections::BTreeMap;

use lemonfiber_ports::media::Kind;
use lemonfiber_ports::Instant;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::guidance::{instances, section};

/// The file the instants are kept in, in the adapter's own directory.
pub const KEPT: &str = "lemonfiber-synced.json";

/// One instance a report names as synced.
#[derive(Debug, serde::Deserialize)]
struct Reported {
    #[serde(rename = "arrType")]
    arr: String,
    #[serde(rename = "instanceName")]
    name: String,
}

/// What Configarr's report holds of a run.
#[derive(Debug, serde::Deserialize)]
struct Written {
    #[serde(rename = "generatedAt")]
    generated: String,
    #[serde(rename = "dryRun")]
    dry_run: bool,
    instances: Vec<Reported>,
}

/// One run Configarr reported, and when.
#[derive(Debug)]
pub struct Report {
    written: Written,
    at: Instant,
}

impl Report {
    /// The report `text` holds, or none where it is not one Configarr writes.
    #[must_use]
    pub fn read(text: &str) -> Option<Self> {
        let written: Written = serde_json::from_str(text).ok()?;
        let generated = OffsetDateTime::parse(&written.generated, &Rfc3339).ok()?;
        let seconds = u64::try_from(generated.unix_timestamp()).ok()?;
        Some(Self {
            written,
            at: Instant::from_seconds(seconds),
        })
    }

    /// Whether the run synced the instance `name` of the curator of `kind`.
    fn synced(&self, kind: Kind, name: &str) -> bool {
        !self.written.dry_run
            && self
                .written
                .instances
                .iter()
                .any(|one| one.arr.eq_ignore_ascii_case(section(kind)) && one.name == name)
    }
}

/// The last sync of one instance.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct Synced {
    base_url: String,
    at: u64,
}

/// The last sync of each instance, by its section and its name.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Kept {
    /// When the report last taken in was generated, as it says it.
    taken: Option<String>,
    synced: BTreeMap<String, BTreeMap<String, Synced>>,
}

impl Kept {
    /// This with `report` taken in, each instance at the address `configuration` gives it;
    /// unchanged where that report was taken in before.
    #[must_use]
    pub fn taking(mut self, report: &Report, configuration: &str) -> Self {
        if self.taken.as_ref() == Some(&report.written.generated) {
            return self;
        }
        self.taken = Some(report.written.generated.clone());
        for kind in Kind::ALL {
            for instance in instances(configuration, kind) {
                if report.synced(kind, instance.name) {
                    let at = self
                        .last_of(kind, instance.name, instance.base_url)
                        .map_or(report.at, |last| last.max(report.at));
                    self.synced
                        .entry(section(kind).to_owned())
                        .or_default()
                        .insert(
                            instance.name.to_owned(),
                            Synced {
                                base_url: instance.base_url.to_owned(),
                                at: at.seconds(),
                            },
                        );
                }
            }
        }
        self
    }

    /// When the instance `name` of the curator of `kind`, at `base_url`, was last synced.
    fn last_of(&self, kind: Kind, name: &str, base_url: &str) -> Option<Instant> {
        self.synced
            .get(section(kind))?
            .get(name)
            .filter(|synced| synced.base_url == base_url)
            .map(|synced| Instant::from_seconds(synced.at))
    }

    /// When the curator of `kind`, as `configuration` names its instances, was last synced,
    /// or none where it never was.
    #[must_use]
    pub fn last(&self, configuration: &str, kind: Kind) -> Option<Instant> {
        instances(configuration, kind)
            .into_iter()
            .filter_map(|instance| self.last_of(kind, instance.name, instance.base_url))
            .max()
    }
}
