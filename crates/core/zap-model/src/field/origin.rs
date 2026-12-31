use zap_base::diag::Span;

/// Why a bound exists (`docs/04-fields.typ`, the origin table). The order of the variants is the canonical
/// order used when statements are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OriginKind {
    /// Computed by the resolver from other fields. Firm: loosen what it was derived from.
    Derived,
    /// Written by the designer.
    Stated,
    /// From a `set` rule or a library default. Soft: a candidate for relaxing.
    Default,
    /// From an interface, a safety standard or a company catalog; the reason names the document.
    Policy,
    /// From the factory or line the build is resolved for. Firm for that build only.
    Target,
}

impl OriginKind {
    pub fn name(self) -> &'static str {
        match self {
            OriginKind::Derived => "derived",
            OriginKind::Stated => "stated",
            OriginKind::Default => "default",
            OriginKind::Policy => "policy",
            OriginKind::Target => "target",
        }
    }
}

/// Where a bound comes from and, optionally, why (`because "..."`, or the document of a policy).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Origin {
    pub kind: OriginKind,
    pub span: Span,
    pub reason: Option<String>,
}

impl Origin {
    pub fn new(kind: OriginKind, span: Span) -> Origin {
        Origin {
            kind,
            span,
            reason: None,
        }
    }
    pub fn derived(span: Span) -> Origin {
        Origin::new(OriginKind::Derived, span)
    }
    pub fn stated(span: Span) -> Origin {
        Origin::new(OriginKind::Stated, span)
    }
    pub fn default_at(span: Span) -> Origin {
        Origin::new(OriginKind::Default, span)
    }
    pub fn policy(span: Span, document: impl Into<String>) -> Origin {
        Origin::new(OriginKind::Policy, span).because(document)
    }
    pub fn target(span: Span) -> Origin {
        Origin::new(OriginKind::Target, span)
    }
    pub fn because(mut self, reason: impl Into<String>) -> Origin {
        self.reason = Some(reason.into());
        self
    }
    /// Defaults are soft (advice may suggest relaxing them); every other origin is firm.
    pub fn is_firm(&self) -> bool {
        self.kind != OriginKind::Default
    }
}

impl core::fmt::Display for Origin {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(self.kind.name())?;
        if let Some(reason) = &self.reason {
            write!(f, " because \"{reason}\"")?;
        }
        Ok(())
    }
}
