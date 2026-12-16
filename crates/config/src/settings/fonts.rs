//! Font choices offered in the settings window.

use std::fmt;

/// A font offered by the settings window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontChoice {
    SegoeUi,
    SegoeUiVariable,
    Arial,
    Calibri,
    Cambria,
    CascadiaCode,
    CascadiaMono,
    Consolas,
    Georgia,
    MicrosoftYaHei,
    Tahoma,
    TrebuchetMs,
    Verdana,
    /// A font family loaded from the user's local font directory
    /// (`~/.local/share/fonts`).
    Custom {
        family: &'static str,
        key: &'static str,
    },
}

impl FontChoice {
    pub const ALL: &'static [Self] = &[
        Self::SegoeUi,
        Self::SegoeUiVariable,
        Self::Arial,
        Self::Calibri,
        Self::Cambria,
        Self::CascadiaCode,
        Self::CascadiaMono,
        Self::Consolas,
        Self::Georgia,
        Self::MicrosoftYaHei,
        Self::Tahoma,
        Self::TrebuchetMs,
        Self::Verdana,
    ];

    /// The Windows font family name. Always static so it can feed
    /// GPUI text styles directly.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SegoeUi => "Segoe UI",
            Self::SegoeUiVariable => "Segoe UI Variable",
            Self::Arial => "Arial",
            Self::Calibri => "Calibri",
            Self::Cambria => "Cambria",
            Self::CascadiaCode => "Cascadia Code",
            Self::CascadiaMono => "Cascadia Mono",
            Self::Consolas => "Consolas",
            Self::Georgia => "Georgia",
            Self::MicrosoftYaHei => "Microsoft YaHei",
            Self::Tahoma => "Tahoma",
            Self::TrebuchetMs => "Trebuchet MS",
            Self::Verdana => "Verdana",
            Self::Custom { family, .. } => family,
        }
    }

    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::SegoeUi => "segoe-ui",
            Self::SegoeUiVariable => "segoe-ui-variable",
            Self::Arial => "arial",
            Self::Calibri => "calibri",
            Self::Cambria => "cambria",
            Self::CascadiaCode => "cascadia-code",
            Self::CascadiaMono => "cascadia-mono",
            Self::Consolas => "consolas",
            Self::Georgia => "georgia",
            Self::MicrosoftYaHei => "microsoft-yahei",
            Self::Tahoma => "tahoma",
            Self::TrebuchetMs => "trebuchet-ms",
            Self::Verdana => "verdana",
            Self::Custom { key, .. } => key,
        }
    }

    /// Creates a choice for a font family discovered in the user's local font
    /// directory. The family name is kept for the lifetime of the process so
    /// it can feed GPUI text styles, which require `'static` names.
    #[must_use]
    pub fn custom(family: &str) -> Self {
        let family = Box::leak(family.trim().to_owned().into_boxed_str());
        let key = Box::leak(format!("custom:{family}").into_boxed_str());

        Self::Custom { family, key }
    }

    pub(super) fn from_key(value: &str) -> Option<Self> {
        let value = value.trim();

        if let Some(family) = value.strip_prefix("custom:") {
            let family = family.trim();

            return (!family.is_empty()).then(|| Self::custom(family));
        }

        let normalized = value.to_ascii_lowercase().replace(' ', "-");

        Self::ALL
            .iter()
            .copied()
            .find(|choice| choice.key() == normalized)
    }
}

impl fmt::Display for FontChoice {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.name())
    }
}
