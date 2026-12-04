pub mod bluesky;
pub mod instagram;
pub mod reddit;
pub mod tiktok;
pub mod twitter;

/// A fixed social-media link ready to be posted back to Discord.
#[derive(Debug, Clone)]
pub struct FixedLink {
    pub platform: Platform,
    pub original_url: String,
    pub fixed_url: String,
    pub translated: bool,
    /// The link points to a last-resort provider that skipped the preflight,
    /// so the embed may not render.
    pub fallback: bool,
}

/// A link we recognised but could not turn into a working embed.
#[derive(Debug, Clone)]
pub struct FailedLink {
    pub platform: Platform,
    pub original_url: String,
    pub reason: String,
}

/// Result of [`fix_links`]: rewritten links plus the ones that failed.
#[derive(Debug, Default)]
pub struct FixOutcome {
    pub fixed: Vec<FixedLink>,
    pub failed: Vec<FailedLink>,
}

impl FixOutcome {
    pub fn is_empty(&self) -> bool {
        self.fixed.is_empty() && self.failed.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Platform {
    Twitter,
    Bluesky,
    Instagram,
    Reddit,
    TikTok,
}

impl std::fmt::Display for Platform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Platform::Twitter => write!(f, "Twitter"),
            Platform::Bluesky => write!(f, "Bluesky"),
            Platform::Instagram => write!(f, "Instagram"),
            Platform::Reddit => write!(f, "Reddit"),
            Platform::TikTok => write!(f, "TikTok"),
        }
    }
}

/// Cheap check (regex only, no network): does `text` contain a link we know how to fix?
pub fn has_fixable_link(text: &str) -> bool {
    twitter::detect(text)
        || bluesky::detect(text)
        || instagram::detect(text)
        || !reddit::fix(text).is_empty()
        || !tiktok::fix(text).is_empty()
}

/// Detect and rewrite every fixable link in `text`.
///
/// Network-backed fixers are issued concurrently; the rest are synchronous.
pub async fn fix_links(text: &str) -> FixOutcome {
    let mut outcome = FixOutcome::default();

    // Platforms that need an async API call (concurrent)
    let (twitter_res, bluesky_res, (instagram_fixed, instagram_failed)) =
        tokio::join!(twitter::fix(text), bluesky::fix(text), instagram::fix(text),);
    outcome.fixed.extend(twitter_res);
    outcome.fixed.extend(bluesky_res);
    outcome.fixed.extend(instagram_fixed);
    outcome.failed.extend(instagram_failed);

    // Platforms that are pure regex rewrite (sync)
    outcome.fixed.extend(reddit::fix(text));
    outcome.fixed.extend(tiktok::fix(text));

    outcome
}

/// Return `true` if the language code indicates we *should* append `/fr`.
/// We skip translation for English and French content.
pub fn should_translate(lang: Option<&str>) -> bool {
    match lang {
        Some("en") | Some("fr") | Some("en-US") | Some("en-GB") | Some("fr-FR") => false,
        Some(_) => true,
        None => false, // unknown language → don't guess
    }
}

/// Cheap content check: does `text` contain a transformed (fixed)
/// social-media URL produced by this bot?
///
/// Used by the handler pipeline to recognise replies to the bot's own
/// social-link reposts without making network calls.
pub fn contains_fixed_link(text: &str) -> bool {
    text.contains("fxtwitter.com")
        || text.contains("fixupx.com")
        || text.contains("fxbsky.app")
        || instagram::FIX_BASES
            .iter()
            .chain(LEGACY_INSTAGRAM_BASES)
            .any(|base| text.contains(base))
        || text.contains("rxddit.com")
        || text.contains("tnktok.com")
}

/// The service behind a link this bot posted.
#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub platform: Platform,
    /// Host of the provider, e.g. `kkinstagram.com`.
    pub host: String,
    /// The Instagram last resort, posted without preflight.
    pub fallback: bool,
}

/// Which network and provider a converted URL comes from, or `None` for
/// any other URL.
pub fn provider_of(url: &str) -> Option<Provider> {
    let parsed = url::Url::parse(url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let host = host.strip_prefix("www.").unwrap_or(&host).to_string();
    let is_instagram = instagram::FIX_BASES
        .iter()
        .chain(LEGACY_INSTAGRAM_BASES)
        .any(|base| {
            base.trim_start_matches("https://")
                .trim_start_matches("www.")
                == host
        });
    let platform = match host.as_str() {
        "fxtwitter.com" | "fixupx.com" => Platform::Twitter,
        "fxbsky.app" => Platform::Bluesky,
        "rxddit.com" => Platform::Reddit,
        "tnktok.com" => Platform::TikTok,
        _ if is_instagram => Platform::Instagram,
        _ => return None,
    };
    Some(Provider {
        platform,
        fallback: instagram::is_unconditional_fallback(url),
        host,
    })
}

/// Instagram providers the bot used to post, so replies to older reposts are
/// still recognised.
const LEGACY_INSTAGRAM_BASES: &[&str] = &["https://vxinstagram.com", "https://www.instagram7.com"];

#[cfg(test)]
mod tests {
    use super::{Platform, contains_fixed_link, provider_of};

    #[test]
    fn names_the_provider_of_converted_links() {
        let p = provider_of("https://kkinstagram.com/reel/ABC").unwrap();
        assert_eq!(p.platform, Platform::Instagram);
        assert_eq!(p.host, "kkinstagram.com");
        assert!(p.fallback);
        let p = provider_of("https://eeinstagram.com/p/ABC").unwrap();
        assert!(!p.fallback);
        assert_eq!(
            provider_of("https://www.instagram7.com/p/ABC")
                .unwrap()
                .host,
            "instagram7.com"
        );
        assert_eq!(
            provider_of("https://fxtwitter.com/a/status/1/fr")
                .unwrap()
                .platform,
            Platform::Twitter
        );
        assert_eq!(
            provider_of("https://fxbsky.app/profile/a/post/b")
                .unwrap()
                .platform,
            Platform::Bluesky
        );
        assert_eq!(
            provider_of("https://rxddit.com/r/a/comments/b")
                .unwrap()
                .platform,
            Platform::Reddit
        );
        assert_eq!(
            provider_of("https://tnktok.com/@a/video/1")
                .unwrap()
                .platform,
            Platform::TikTok
        );
        assert!(provider_of("https://www.instagram.com/p/ABC").is_none());
        assert!(provider_of("https://klipy.com/gifs/ah").is_none());
    }

    #[test]
    fn recognises_current_and_legacy_instagram_providers() {
        for url in [
            "https://eeinstagram.com/reel/ABC",
            "https://uuinstagram.com/p/ABC",
            "https://fxinstagram.com/p/ABC",
            "https://zzinstagram.com/p/ABC",
            "https://instagramfix.com/p/ABC",
            "https://kkinstagram.com/reel/ABC",
            "https://vxinstagram.com/p/ABC",
            "https://www.instagram7.com/p/ABC",
        ] {
            assert!(contains_fixed_link(url), "{url}");
        }
    }

    #[test]
    fn ignores_original_instagram_links() {
        assert!(!contains_fixed_link("https://www.instagram.com/p/ABC"));
        assert!(!contains_fixed_link("https://instagram.com/reel/ABC"));
    }
}
