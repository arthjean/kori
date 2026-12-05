// SPDX-FileCopyrightText: 2026 Arthur Jean
// SPDX-License-Identifier: GPL-3.0-or-later

//! The lines `kori-update` prints, read the way the window needs them.
//!
//! The updater on disk may be newer than this window (a package upgrade
//! replaces it under a window still running), so a field it adds is ignored,
//! and a line with an unknown `event` or a `schema` other than 1 is logged
//! and dropped rather than guessed at.

use serde::Deserialize;

/// The contract version this window reads.
pub const SCHEMA: u64 = 1;

/// One event, as far as the window acts on it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Line {
    Available {
        version: String,
    },
    UpToDate {
        version: String,
    },
    NoRelease,
    Refused {
        reason: String,
    },
    Failed {
        reason: String,
        #[serde(default)]
        code: Option<u32>,
        #[serde(default)]
        details: Option<String>,
    },
    Skipped,
    Busy,
    Progress {
        percent: Option<u8>,
    },
    Downloaded {
        version: String,
        orchestrator: String,
        #[serde(default)]
        package: Option<String>,
    },
    Installed {
        version: String,
    },
    Cancelled,
    Manual {
        command: String,
    },
    Config {
        auto_check: bool,
    },
    Status(Box<Status>),
    Notes {
        version: String,
        text: String,
    },
}

impl Line {
    /// Whether this event ends the run that printed it. `progress` alone
    /// does not: every other event is a command's single answer.
    pub fn is_final(&self) -> bool {
        !matches!(self, Line::Progress { .. })
    }
}

/// What `kori-update status` says about this install.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Status {
    pub method: String,
    pub route: String,
    /// The installed version: the updater's own.
    pub version: String,
    /// The stable path of the window's binary for this install.
    pub kori: String,
    #[serde(default)]
    pub last_outcome: Option<LastOutcome>,
}

/// How the last restart ended, as `update.json` keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct LastOutcome {
    pub outcome: String,
    pub at: u64,
    #[serde(default)]
    pub expected_version: Option<String>,
    #[serde(default)]
    pub daemon_version: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    #[serde(default)]
    pub root_command: Option<String>,
}

/// Why a line was not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unread {
    /// Not a JSON object.
    Malformed,
    /// A `schema` other than [`SCHEMA`].
    Schema(Option<u64>),
    /// An `event` this window does not know, or one missing fields it needs.
    Unknown(String),
}

/// Reads one line.
pub fn parse(text: &str) -> Result<Line, Unread> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|_| Unread::Malformed)?;
    let schema = value.get("schema").and_then(serde_json::Value::as_u64);
    if schema != Some(SCHEMA) {
        return Err(Unread::Schema(schema));
    }
    let event = value
        .get("event")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_owned();
    serde_json::from_value(value).map_err(|_| Unread::Unknown(event))
}

/// Reads one line, logging and dropping one this window cannot read.
pub fn read(text: &str) -> Option<Line> {
    match parse(text) {
        Ok(line) => Some(line),
        Err(unread) => {
            eprintln!("kori: ignored a line from kori-update ({unread:?}): {text}");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_events_are_read_and_new_fields_are_ignored() {
        assert_eq!(
            parse(r#"{"schema":1,"event":"available","version":"9.9.9","route":"self"}"#),
            Ok(Line::Available {
                version: "9.9.9".into()
            })
        );
        assert_eq!(
            parse(r#"{"schema":1,"event":"progress","percent":null}"#),
            Ok(Line::Progress { percent: None })
        );
        assert_eq!(
            parse(r#"{"schema":1,"event":"failed","reason":"packagekit","code":16,"details":"x"}"#),
            Ok(Line::Failed {
                reason: "packagekit".into(),
                code: Some(16),
                details: Some("x".into())
            })
        );
        let status = parse(
            r#"{"schema":1,"event":"status","method":"tarball","route":"self","version":"0.1.2",
                "root":"/h/.local","kori":"/h/.local/bin/kori","korid":"/h/.local/bin/korid",
                "kori_update":"/h/.local/bin/kori-update",
                "last_outcome":{"outcome":"ok","at":5,"expected_version":"0.1.2"}}"#,
        );
        let Ok(Line::Status(status)) = status else {
            panic!("{status:?}");
        };
        assert_eq!(status.route, "self");
        assert_eq!(status.last_outcome.unwrap().outcome, "ok");
    }

    #[test]
    fn an_unknown_event_or_another_schema_is_not_read() {
        assert_eq!(
            parse(r#"{"schema":1,"event":"teleported"}"#),
            Err(Unread::Unknown("teleported".into()))
        );
        assert_eq!(
            parse(r#"{"schema":2,"event":"available","version":"9.9.9"}"#),
            Err(Unread::Schema(Some(2)))
        );
        assert_eq!(
            parse(r#"{"event":"available","version":"9.9.9"}"#),
            Err(Unread::Schema(None))
        );
        assert_eq!(parse("kori-update 0.1.1"), Err(Unread::Malformed));
        assert_eq!(read(r#"{"schema":1,"event":"teleported"}"#), None);
    }
}
