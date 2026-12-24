//! The app's strings. All are English except predicted echo's (`typing`),
//! which also have Japanese. The sheet can reuse the pinned Fluent engine in P11.
use sheprd_i18n::{Catalog, File, FluentArgs};
use std::sync::LazyLock;
const FILES: &[File] = &[
    File {
        language: "en-US",
        feature: "commands",
        source: include_str!("commands.ftl"),
    },
    File {
        language: "en-US",
        feature: "settings-fonts",
        source: include_str!("locales/settings-fonts.ftl"),
    },
    File {
        language: "en-US",
        feature: "settings-ipad",
        source: include_str!("locales/settings-ipad.ftl"),
    },
    File {
        language: "en-US",
        feature: "ipad-settings-sheet",
        source: include_str!("locales/ipad-settings-sheet.ftl"),
    },
];
static ENGLISH: LazyLock<Option<Catalog>> = LazyLock::new(|| match Catalog::english(FILES) {
    Ok(catalog) => Some(catalog),
    Err(error) => {
        tracing::error!(%error, "English catalog failed");
        None
    }
});
pub(crate) fn command(info: &sheprd_commands::CommandInfo) -> String {
    let Some(catalog) = ENGLISH.as_ref() else {
        return info.name.to_owned();
    };
    if !catalog.has(info.message) {
        return info.name.to_owned();
    }
    if let Some(number) = info.command.number() {
        let mut args = FluentArgs::new();
        args.set("number", number);
        catalog.text_with(info.message, &args)
    } else {
        catalog.text(info.message)
    }
}

/// Predicted echo's words, in the first of the system's languages that has
/// them, else in English.
pub(crate) mod typing {
    use sheprd_i18n::{Catalog, File, FluentArgs, FluentValue};
    use std::sync::LazyLock;

    pub(super) const FILES: &[File] = &[
        File {
            language: "en-US",
            feature: "typing",
            source: include_str!("locales/typing.ftl"),
        },
        File {
            language: "ja",
            feature: "typing",
            source: include_str!("locales/typing.ja.ftl"),
        },
    ];

    static CATALOG: LazyLock<Option<Catalog>> = LazyLock::new(|| {
        // Tests read the English words, whatever the host's language is.
        let system = if cfg!(test) {
            Vec::new()
        } else {
            sheprd_i18n::system_languages()
        };
        let locale = sheprd_i18n::negotiate(&system, &Catalog::available(FILES));
        Catalog::new(FILES, locale)
            .inspect_err(|error| tracing::error!(%error, "typing catalog failed"))
            .ok()
    });

    pub(crate) fn text(id: &str) -> String {
        with(id, &[])
    }

    pub(crate) fn with(id: &str, values: &[(&'static str, FluentValue<'static>)]) -> String {
        CATALOG
            .as_ref()
            .map_or_else(|| id.to_owned(), |catalog| format(catalog, id, values))
    }

    /// Without the marks Fluent puts around a value: the report is copied as
    /// plain text.
    pub(super) fn format(
        catalog: &Catalog,
        id: &str,
        values: &[(&'static str, FluentValue<'static>)],
    ) -> String {
        let mut args = FluentArgs::new();
        for (name, value) in values {
            args.set(*name, value.clone());
        }
        catalog
            .text_with(id, &args)
            .replace(['\u{2068}', '\u{2069}'], "")
    }

    /// The setting's words, which its row borrows for as long as the app runs.
    pub(crate) struct Setting {
        pub(crate) title: String,
        pub(crate) detail: String,
        pub(crate) off: String,
        pub(crate) on: String,
    }

    pub(crate) static SETTING: LazyLock<Setting> = LazyLock::new(|| Setting {
        title: text("typing-setting"),
        detail: text("typing-setting-detail"),
        off: text("typing-setting-off"),
        on: text("typing-setting-on"),
    });
}

#[cfg(test)]
#[path = "i18n_tests.rs"]
mod tests;
