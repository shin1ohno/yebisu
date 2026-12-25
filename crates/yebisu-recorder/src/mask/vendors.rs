//! Tokens that their makers mark with a prefix. One table says everything
//! about them: a prefix that one list had and the next one had not was a hole.

use std::fmt::Write;

/// Characters that a token goes on with, as a pattern says it.
const WORD: &str = "A-Za-z0-9";
const URL: &str = "A-Za-z0-9_-";
const BASE64: &str = "A-Za-z0-9+/=_-";
const HEX: &str = "0-9a-f";
const DOTTED: &str = "A-Za-z0-9._-";

/// Where a prefix can stand, and what else begins like it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    /// Nothing but a token has it: also right after a letter, as in `\nghp_…`
    /// inside a JSON string.
    Anywhere,
    /// At the start of a word.
    Start,
    /// At the start of a word, but names begin like it too: `npm_config`.
    Name,
}
use Place::{Anywhere, Name, Start};

pub(super) struct Vendor {
    /// What everybody knows of the token.
    prefix: &'static str,
    /// What the rest consists of, and how long it is at least.
    rest: &'static str,
    least: usize,
    /// Characters after the prefix that are enough when the end was cut off;
    /// 0 where a few prove nothing.
    cut: usize,
    place: Place,
}

const fn of(
    prefix: &'static str,
    rest: &'static str,
    least: usize,
    cut: usize,
    place: Place,
) -> Vendor {
    Vendor {
        prefix,
        rest,
        least,
        cut,
        place,
    }
}

#[rustfmt::skip]
pub(super) const VENDORS: &[Vendor] = &[
    // keep-sorted start
    of("1//0", URL, 20, 8, Start),
    of("ABSKQmVkcm9ja0FQSUtleS", BASE64, 20, 8, Start),
    of("AGE-SECRET-KEY-1", "0-9A-Z", 58, 4, Start),
    of("AIza", URL, 35, 6, Anywhere),
    of("AKCp", WORD, 60, 0, Start),
    of("apify_api_", WORD, 30, 4, Start),
    of("AQ.Ab", URL, 30, 8, Start),
    of("ATATT3", BASE64, 40, 8, Start),
    of("ATBB", WORD, 32, 0, Start),
    of("ATCTT3", BASE64, 40, 8, Start),
    of("bkaj_", WORD, 32, 8, Start),
    of("bkct_", WORD, 32, 8, Start),
    of("bkua_", WORD, 32, 8, Start),
    of("CCIPAT_", "A-Za-z0-9_", 40, 8, Start),
    of("CCIPRJ_", "A-Za-z0-9_", 40, 8, Start),
    of("cio", WORD, 32, 0, Name),
    of("dapi", HEX, 32, 0, Name),
    of("dckr_oat_", URL, 20, 4, Start),
    of("dckr_pat_", URL, 20, 4, Start),
    of("doo_v1_", HEX, 64, 8, Start),
    of("dop_v1_", HEX, 64, 8, Start),
    of("dor_v1_", HEX, 64, 8, Start),
    of("dp.ct.", DOTTED, 40, 8, Start),
    of("dp.pt.", DOTTED, 40, 8, Start),
    of("dp.sa.", DOTTED, 40, 8, Start),
    of("dp.st.", DOTTED, 40, 8, Start),
    of("e2b_", HEX, 40, 0, Name),
    of("figd_", URL, 30, 8, Start),
    of("fm1a_", BASE64, 40, 8, Start),
    of("fm1r_", BASE64, 40, 8, Start),
    of("fm2_", BASE64, 40, 8, Start),
    of("gho_", WORD, 36, 4, Anywhere),
    of("ghp_", WORD, 36, 4, Anywhere),
    of("ghr_", WORD, 36, 4, Anywhere),
    of("ghs_", WORD, 36, 4, Anywhere),
    of("ghu_", WORD, 36, 4, Anywhere),
    of("github_pat_", "A-Za-z0-9_", 22, 4, Anywhere),
    of("glagent-", URL, 20, 4, Anywhere),
    of("glc_", BASE64, 32, 8, Name),
    of("glcbt-", URL, 20, 4, Anywhere),
    of("gldt-", URL, 20, 4, Anywhere),
    of("glffct-", URL, 20, 4, Anywhere),
    of("glft-", URL, 20, 4, Anywhere),
    of("glimt-", URL, 20, 4, Anywhere),
    of("gloas-", URL, 20, 4, Anywhere),
    of("glpat-", URL, 20, 4, Anywhere),
    of("glptt-", URL, 20, 4, Anywhere),
    of("glrt-", URL, 20, 4, Anywhere),
    of("glsa_", "A-Za-z0-9_", 32, 8, Name),
    of("glsoat-", URL, 20, 4, Anywhere),
    of("GOCSPX-", URL, 20, 4, Start),
    of("gsk_", WORD, 40, 8, Name),
    of("hf_", WORD, 30, 8, Name),
    of("hvb.", URL, 20, 8, Name),
    of("hvr.", URL, 20, 8, Name),
    of("hvs.", URL, 20, 8, Name),
    of("jina_", WORD, 40, 0, Name),
    of("key-", HEX, 32, 0, Name),
    of("lin_api_", WORD, 32, 4, Start),
    of("lin_oauth_", WORD, 32, 4, Start),
    of("nfb_", WORD, 36, 0, Name),
    of("nfc_", WORD, 36, 0, Name),
    of("nfo_", WORD, 36, 0, Name),
    of("nfp_", WORD, 36, 0, Name),
    of("nfu_", WORD, 36, 0, Name),
    of("npm_", WORD, 36, 8, Name),
    of("NRAK-", "0-9A-Z", 27, 8, Start),
    of("ntn_", WORD, 40, 8, Name),
    of("nvapi-", URL, 40, 8, Name),
    of("ops_eyJ", URL, 40, 8, Start),
    of("pat-eu1-", "0-9a-f-", 36, 8, Start),
    of("pat-na1-", "0-9a-f-", 36, 8, Start),
    of("phx_", WORD, 40, 8, Name),
    of("PMAK-", "0-9a-f-", 59, 8, Start),
    of("pplx-", WORD, 40, 8, Name),
    of("pscale_oauth_", DOTTED, 30, 8, Name),
    of("pscale_pw_", DOTTED, 30, 8, Name),
    of("pscale_tkn_", DOTTED, 30, 8, Name),
    of("pul-", HEX, 40, 0, Name),
    of("pypi-", URL, 50, 0, Name),
    of("pypi-AgEIcHlwaS5vcmc", URL, 20, 4, Start),
    of("r8_", WORD, 30, 8, Name),
    of("rk_live_", WORD, 16, 4, Start),
    of("rk_test_", WORD, 16, 8, Start),
    of("rubygems_", HEX, 48, 8, Name),
    of("sb_secret_", URL, 20, 8, Name),
    of("sbp_", HEX, 40, 8, Name),
    of("secret_", WORD, 43, 0, Name),
    of("SG.", DOTTED, 33, 0, Name),
    of("shpat_", "0-9A-Fa-f", 32, 8, Name),
    of("shpca_", "0-9A-Fa-f", 32, 8, Name),
    of("shppa_", "0-9A-Fa-f", 32, 8, Name),
    of("shpss_", "0-9A-Fa-f", 32, 8, Name),
    of("shpua_", "0-9A-Fa-f", 32, 8, Name),
    of("sk-", URL, 20, 0, Name),
    of("sk-admin-", URL, 20, 8, Name),
    of("sk-ant-", URL, 20, 4, Anywhere),
    of("sk-ant-admin01-", URL, 20, 4, Anywhere),
    of("sk-ant-api03-", URL, 20, 4, Anywhere),
    of("sk-ant-oat01-", URL, 20, 4, Anywhere),
    of("sk-ant-ort01-", URL, 20, 4, Anywhere),
    of("sk-or-v1-", URL, 20, 4, Start),
    of("sk-proj-", URL, 20, 4, Start),
    of("sk-svcacct-", URL, 20, 4, Start),
    of("sk_live_", WORD, 16, 4, Start),
    of("sk_test_", WORD, 16, 8, Start),
    of("sl.", URL, 60, 0, Name),
    of("sl.u.", URL, 60, 0, Name),
    of("sntrys_", BASE64, 40, 8, Name),
    of("sntryu_", BASE64, 40, 8, Name),
    of("sq0atp-", URL, 22, 8, Start),
    of("sq0csp-", URL, 22, 8, Start),
    of("tskey-api-", "A-Za-z0-9-", 10, 4, Start),
    of("tskey-auth-", "A-Za-z0-9-", 10, 4, Start),
    of("tskey-client-", "A-Za-z0-9-", 10, 4, Start),
    of("tskey-scim-", "A-Za-z0-9-", 10, 4, Start),
    of("tskey-webhook-", "A-Za-z0-9-", 10, 4, Start),
    of("tvly-", "A-Za-z0-9-", 24, 8, Name),
    of("vca_", WORD, 40, 0, Name),
    of("vcp_", WORD, 40, 0, Name),
    of("whsec_", BASE64, 24, 8, Start),
    of("xai-", WORD, 40, 8, Name),
    of("xapp-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xkeysib-", "0-9a-f-", 64, 8, Start),
    of("xoxa-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxb-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxc-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxd-", "A-Za-z0-9%+/=_-", 10, 4, Anywhere),
    of("xoxe-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxe.xoxb-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxe.xoxp-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxo-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxp-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxr-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("xoxs-", "A-Za-z0-9-", 10, 4, Anywhere),
    of("ya29.", URL, 20, 8, Start),
    // keep-sorted end
];

/// Length of the longest known prefix that `token` begins with.
pub(super) fn prefix_of(token: &str) -> Option<usize> {
    VENDORS
        .iter()
        .map(|vendor| vendor.prefix)
        .filter(|prefix| token.starts_with(prefix))
        .map(str::len)
        .max()
}

/// The prefixes in lower case, and whether they count inside a word too: a line
/// without any of them has no such token.
pub(super) fn anchors() -> impl Iterator<Item = (String, bool)> {
    VENDORS.iter().map(|vendor| {
        let anywhere = vendor.place == Anywhere;
        (vendor.prefix.to_ascii_lowercase(), anywhere)
    })
}

/// One pattern out of what `each` says for the vendors it wants. Its first
/// group that takes part is the value.
fn either(each: impl Fn(&Vendor) -> Option<String>) -> String {
    let (mut anywhere, mut start) = (String::new(), String::new());
    // The longer prefix first: `sk-ant-` before `sk-`.
    let mut vendors: Vec<&Vendor> = VENDORS.iter().collect();
    vendors.sort_by_key(|vendor| std::cmp::Reverse(vendor.prefix.len()));
    for vendor in vendors {
        if let Some(rest) = each(vendor) {
            let place = match vendor.place {
                Anywhere => &mut anywhere,
                Start | Name => &mut start,
            };
            let bar = if place.is_empty() { "" } else { "|" };
            // Writing to a string cannot fail.
            let _ = write!(place, "{bar}{}{rest}", regex::escape(vendor.prefix));
        }
    }
    format!(r"({anywhere})|(?:(?-u:\b)|\\[nrt]|%[0-9A-Fa-f]{{2}})({start})")
}

/// Whole tokens.
pub(super) fn whole() -> String {
    either(|vendor| Some(format!("[{}]{{{},}}", vendor.rest, vendor.least)))
}

/// Tokens that a narrow column, an ellipsis or a slow typist cut. A few
/// letters can be a word: the match has to pass `is_cut_token` too.
pub(super) fn cut() -> String {
    either(|vendor| (vendor.cut > 0).then(|| format!("[{}]{{{},}}", vendor.rest, vendor.cut)))
}

/// Tokens at the end of a line that can still grow. The first group that takes
/// part is what comes after the prefix.
pub(super) fn unfinished() -> String {
    let mut kinds = Vec::new();
    for named in [false, true] {
        for rest in rests() {
            let prefixes: Vec<String> = VENDORS
                .iter()
                .filter(|vendor| vendor.rest == rest && (vendor.place == Name) == named)
                .map(|vendor| regex::escape(vendor.prefix))
                .collect();
            if prefixes.is_empty() {
                continue;
            }
            // Small letters alone are a name: `sk-learn`, `npm_config`.
            let value = if named {
                let sign = if rest == HEX { "0-9" } else { "A-Z0-9" };
                format!("[{rest}]{{0,39}}[{sign}][{rest}]{{0,39}}")
            } else {
                format!("[{rest}]{{1,39}}")
            };
            kinds.push(format!("(?:{})({value})", prefixes.join("|")));
        }
    }
    format!(r"(?-u:\b)(?:{})$", kinds.join("|"))
}

fn rests() -> Vec<&'static str> {
    let mut rests: Vec<&str> = VENDORS.iter().map(|vendor| vendor.rest).collect();
    rests.sort_unstable();
    rests.dedup();
    rests
}

/// Where a Discord bot's token ends: it has no prefix, only two dots seven
/// places apart. The answer is cheap, the rule then looks properly.
pub(super) fn dotted(text: &str) -> impl Iterator<Item = usize> + '_ {
    let bytes = text.as_bytes();
    text.match_indices('.')
        .map(|(at, _)| at)
        .filter(|at| bytes.get(at + 7) == Some(&b'.'))
        .map(|at| at + 8)
}

#[cfg(test)]
#[path = "vendors_tests.rs"]
mod tests;
