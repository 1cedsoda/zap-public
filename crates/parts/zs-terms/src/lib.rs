//! Licences travel with data. Every claim and artifact names the terms it came under; a derived artifact
//! carries the terms of all its inputs; every exit (web, export, publish, API, MCP) asks [`permit`] before
//! anything leaves, and every bulk exit writes a [`notices`] file (`docs/parts/11-trust.typ`, "Licences").

use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use zs_model::{Licence, LicenceClass, Obligation, Scope, TermsRecord, TermsRef};

/// The effective licence of something made from inputs under these terms: the most restrictive class,
/// every obligation of every input. An empty input set is our own work.
pub fn effective(records: &[&TermsRecord]) -> Licence {
    let mut class = LicenceClass::Open;
    let mut obligations: Vec<Obligation> = Vec::new();
    let mut spdx: BTreeSet<String> = BTreeSet::new();
    for r in records {
        class = class.max(r.licence.class);
        if let Some(s) = &r.licence.spdx {
            spdx.insert(s.clone());
        }
        for o in &r.licence.obligations {
            if !obligations.contains(o) {
                obligations.push(o.clone());
            }
        }
    }
    let spdx = match spdx.len() {
        0 => None,
        _ => Some(spdx.into_iter().collect::<Vec<_>>().join(" AND ")),
    };
    Licence {
        spdx,
        class,
        obligations,
    }
}

/// Unions term references, keeping the newest version per terms id only when asked to re-evaluate; by
/// default every version that reached the artifact is kept, so a terms change can find what it touched.
pub fn merge_refs<'a>(lists: impl IntoIterator<Item = &'a [TermsRef]>) -> Vec<TermsRef> {
    let mut set: BTreeSet<TermsRef> = BTreeSet::new();
    for l in lists {
        set.extend(l.iter().cloned());
    }
    set.into_iter().collect()
}

/// Where data leaves the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Exit {
    /// One part shown in the browser.
    Web,
    /// One part through the API or MCP.
    Api,
    /// Files for one part or one BOM in a CAD format.
    Export,
    /// A mirror shard: bulk redistribution.
    Publish,
}

/// Who receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "who", content = "tenant", rename_all = "snake_case")]
pub enum Audience {
    Anyone,
    Tenant(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Refusal {
    pub exit: Exit,
    pub class: LicenceClass,
    pub reason: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} refused ({:?}): {}", self.exit, self.class, self.reason)
    }
}

/// Whether data under `licence`, recorded in `scope`, may leave through `exit` to `audience`.
pub fn permit(licence: &Licence, scope: &Scope, exit: Exit, audience: &Audience) -> Result<(), Refusal> {
    let refuse = |reason: &str| {
        Err(Refusal {
            exit,
            class: licence.class,
            reason: reason.to_owned(),
        })
    };
    if let Scope::Tenant(owner) = scope
        && audience != &Audience::Tenant(owner.clone())
    {
        return refuse("tenant data is only served inside its tenant");
    }
    if !licence.may_store() {
        return refuse("terms do not allow keeping a copy, and this is one");
    }
    match licence.class {
        LicenceClass::Open | LicenceClass::Attribution | LicenceClass::ShareAlike => Ok(()),
        LicenceClass::NoRedistribution => match exit {
            Exit::Web | Exit::Api | Exit::Export => Ok(()),
            Exit::Publish => refuse("terms allow use and display, not bulk redistribution"),
        },
        LicenceClass::UserImportOnly => match audience {
            Audience::Tenant(_) if matches!(scope, Scope::Tenant(_)) => Ok(()),
            _ => refuse("imported for one user only"),
        },
        LicenceClass::Unknown => refuse("terms not checked yet"),
    }
}

/// Whether data nobody keeps may be shown to `audience` right after it was fetched. [`permit`] refuses such
/// data, since what it is asked about is a copy; here only the owner of the account it was fetched with may
/// see it, never the public.
pub fn permit_live(licence: &Licence, audience: &Audience) -> Result<(), Refusal> {
    let refuse = |reason: &str| {
        Err(Refusal {
            exit: Exit::Web,
            class: licence.class,
            reason: reason.to_owned(),
        })
    };
    match (licence.class, audience) {
        (LicenceClass::Unknown, _) => refuse("terms not checked yet"),
        (_, Audience::Anyone) => refuse("shown only to the owner of the account it was fetched with"),
        (_, Audience::Tenant(_)) => Ok(()),
    }
}
/// A notices file for a set of terms records: who to credit, what share-alike applies, what may not be
/// done with the data. Deterministic, so it can be compared and hashed.
pub fn notices(records: &[&TermsRecord]) -> String {
    let mut recs: Vec<&&TermsRecord> = records.iter().collect();
    recs.sort_by(|a, b| (&a.id, a.version).cmp(&(&b.id, b.version)));
    recs.dedup_by(|a, b| a.id == b.id && a.version == b.version);
    let mut out = String::from("Third-party data notices\n========================\n\n");
    for r in recs {
        out.push_str(&format!(
            "{} (terms version {}, {})\n",
            r.connection, r.version, r.url
        ));
        out.push_str(&format!(
            "  licence: {}{}\n",
            r.licence.spdx.as_deref().unwrap_or("proprietary terms"),
            if r.verified { "" } else { " (unverified)" }
        ));
        for o in &r.licence.obligations {
            let line = match o {
                Obligation::Attribute { text } => format!("  attribution: {text}"),
                Obligation::ShareAlike { spdx } => {
                    format!("  share-alike: derived data stays under {spdx}")
                }
                Obligation::NoBulkExport => "  no bulk export of this data".to_owned(),
                Obligation::NoStore => "  not stored: shown live only".to_owned(),
                Obligation::LinkBack { url } => format!("  link back: {url}"),
            };
            out.push_str(&line);
            out.push('\n');
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, class: LicenceClass, ob: Vec<Obligation>) -> TermsRecord {
        TermsRecord {
            id: id.into(),
            connection: id.into(),
            version: 1,
            url: format!("https://{id}"),
            fetched: None,
            text_hash: None,
            licence: Licence {
                spdx: Some(format!("{id}-lic")),
                class,
                obligations: ob,
            },
            verified: true,
            note: String::new(),
        }
    }

    #[test]
    fn what_may_not_be_kept_is_shown_live_to_its_owner_only() {
        let live = rec(
            "digikey",
            LicenceClass::NoRedistribution,
            vec![Obligation::NoStore],
        )
        .licence;
        let owner = Audience::Tenant("7".into());
        assert!(permit(&live, &Scope::Public, Exit::Web, &owner).is_err());
        assert!(permit_live(&live, &owner).is_ok());
        assert!(permit_live(&live, &Audience::Anyone).is_err());
        let unread = rec("x", LicenceClass::Unknown, vec![]).licence;
        assert!(permit_live(&unread, &owner).is_err());
    }

    #[test]
    fn propagation_takes_the_most_restrictive_and_all_obligations() {
        let sa = rec(
            "kicad",
            LicenceClass::ShareAlike,
            vec![Obligation::ShareAlike {
                spdx: "CC-BY-SA-4.0".into(),
            }],
        );
        let nr = rec(
            "jlcpcb",
            LicenceClass::NoRedistribution,
            vec![Obligation::NoBulkExport],
        );
        let l = effective(&[&sa, &nr]);
        assert_eq!(l.class, LicenceClass::NoRedistribution);
        assert_eq!(l.obligations.len(), 2);
        assert_eq!(effective(&[]).class, LicenceClass::Open);
    }

    #[test]
    fn publish_refuses_no_redistribution_but_web_allows() {
        let l = effective(&[&rec("jlcpcb", LicenceClass::NoRedistribution, vec![])]);
        assert!(permit(&l, &Scope::Public, Exit::Web, &Audience::Anyone).is_ok());
        assert!(permit(&l, &Scope::Public, Exit::Publish, &Audience::Anyone).is_err());
    }

    #[test]
    fn tenant_data_stays_in_its_tenant() {
        let l = effective(&[&rec("upload", LicenceClass::UserImportOnly, vec![])]);
        let scope = Scope::Tenant("acme".into());
        assert!(permit(&l, &scope, Exit::Web, &Audience::Tenant("acme".into())).is_ok());
        assert!(permit(&l, &scope, Exit::Web, &Audience::Tenant("other".into())).is_err());
        assert!(permit(&l, &scope, Exit::Web, &Audience::Anyone).is_err());
    }

    #[test]
    fn live_only_data_is_refused_to_the_public_at_every_exit() {
        let l = effective(&[&rec(
            "digikey",
            LicenceClass::UserImportOnly,
            vec![Obligation::NoStore],
        )]);
        assert!(!l.may_store());
        for exit in [Exit::Web, Exit::Api, Exit::Export, Exit::Publish] {
            assert!(permit(&l, &Scope::Public, exit, &Audience::Anyone).is_err());
        }
    }
}
