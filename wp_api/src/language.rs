//! How requests ask for a language.
//!
//! An app gives the same [`WpLanguageProvider`] to its clients, whichever kind of site they're for. Not
//! every endpoint reads a language the same way, and some don't read one, so the library works out what to
//! send with each request:
//!
//! 1. The app's language, when the endpoint reads one.
//! 2. Otherwise the user's language, `_locale=user`, when the endpoint reads that and the app hasn't
//!    turned it off.
//! 3. Otherwise nothing, and the server chooses.

use crate::{
    request::endpoint::{ApiUrlResolver, DerivedRequest},
    wp_com::language::WPComLanguage,
};
use std::fmt::Debug;
use url::Url;

/// The value of `_locale` that asks for the language in the user's profile.
const USER_LOCALE: &str = "user";

/// The language an app wants responses in, and what to do when a request can't ask for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct WpLanguagePreference {
    /// The app's language, or `None` when it isn't one of [`WPComLanguage`].
    ///
    /// Most WordPress.com endpoints read it, and so does `/wp/v2` for a site on WordPress.com. WordPress
    /// itself doesn't, so it isn't sent to other sites.
    pub language: Option<WPComLanguage>,
    /// Whether to ask for the language in the user's profile when `language` can't be sent, because it's
    /// `None` or because the endpoint doesn't read it.
    ///
    /// WordPress itself reads this, so it's sent to sites that aren't on WordPress.com. It doesn't change
    /// WordPress's own text, such as its error messages, for a request signed in with an application
    /// password. WordPress loads its translations before it accepts the password, so that text is in the
    /// site's language.
    ///
    /// On WordPress.com, `/wp/v2` and most of `/wpcom/v2` read it, and `/rest/v1.1`, `/rest/v1.2` and
    /// `/rest/v1.3` don't.
    #[uniffi(default = true)]
    pub falls_back_to_user_language: bool,
}

impl WpLanguagePreference {
    /// `language`, with the user's language as the fallback.
    pub fn new(language: Option<WPComLanguage>) -> Self {
        Self {
            language,
            falls_back_to_user_language: true,
        }
    }

    /// Never asks for a language, so the server chooses.
    pub fn server_default() -> Self {
        Self {
            language: None,
            falls_back_to_user_language: false,
        }
    }
}

/// Supplies the language an app wants responses in.
///
/// It's asked each time a request that can carry a language is created. An app whose language can change
/// returns the current one, and doesn't have to create its clients again.
#[uniffi::export(with_foreign)]
pub trait WpLanguageProvider: Send + Sync + Debug {
    fn language_preference(&self) -> WpLanguagePreference;
}

/// A preference that doesn't change is its own provider.
impl WpLanguageProvider for WpLanguagePreference {
    fn language_preference(&self) -> WpLanguagePreference {
        *self
    }
}

/// The query parameter that an endpoint reads a language from, and the values it understands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LanguageParam {
    /// The endpoint doesn't read a language.
    None,
    /// A language's code, in the parameter with this name.
    Code(&'static str),
    /// A language's code, or `user`, in `_locale`.
    CodeOrUser,
    /// Only `user`, in `_locale`.
    User,
}

impl LanguageParam {
    /// What the endpoints of a site's own REST API read, such as `/wp/v2`: only `user`, unless the server
    /// also reads a language's code, as WordPress.com does.
    pub(crate) fn for_site_rest_api(api_url_resolver: &dyn ApiUrlResolver) -> Self {
        if api_url_resolver.reads_language_codes() {
            Self::CodeOrUser
        } else {
            Self::User
        }
    }

    fn query_pair(self, preference: WpLanguagePreference) -> Option<(&'static str, &'static str)> {
        let code = preference.language.map(|language| language.slug_str());
        let user = preference
            .falls_back_to_user_language
            .then_some(USER_LOCALE);
        match self {
            Self::None => None,
            Self::Code(name) => code.map(|code| (name, code)),
            Self::CodeOrUser => code.or(user).map(|value| ("_locale", value)),
            Self::User => user.map(|user| ("_locale", user)),
        }
    }
}

/// Adds the language to the URL of `request`, when there's one to send.
pub fn append_language_query_pair(
    url: &mut Url,
    request: &impl DerivedRequest,
    api_url_resolver: &dyn ApiUrlResolver,
    language_provider: Option<&dyn WpLanguageProvider>,
) {
    let param = request.language_param(api_url_resolver);
    if param == LanguageParam::None {
        return;
    }
    if let Some((name, value)) =
        language_provider.and_then(|provider| param.query_pair(provider.language_preference()))
    {
        url.query_pairs_mut().append_pair(name, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        jetpack::endpoint::connection_endpoint::ConnectionRequestEndpoint,
        parsed_url::ParsedUrl,
        request::endpoint::{
            ApiEndpointUrl, WpOrgSiteApiUrlResolver, abilities_endpoint::AbilitiesRequestEndpoint,
            plugins_endpoint::PluginsRequestEndpoint,
        },
        wp_com::{
            WpComBaseUrl, WpComSiteId,
            endpoint::{
                WpComApiClientInternalUrlResolver, WpComDotOrgApiUrlResolver,
                domains_endpoint::DomainsRequestEndpoint,
                languages_endpoint::LanguagesRequestEndpoint,
                reader_posts_endpoint::ReaderPostsRequestEndpoint,
                segments_endpoint::SegmentsRequestEndpoint,
            },
            reader_posts::ReaderTagSlug,
        },
    };
    use rstest::rstest;
    use std::sync::Arc;

    const SPANISH: Option<WPComLanguage> = Some(WPComLanguage::Spanish);

    #[rstest]
    #[case::none(LanguageParam::None, SPANISH, true, None)]
    #[case::code(LanguageParam::Code("locale"), SPANISH, true, Some(("locale", "es")))]
    #[case::code_without_a_language(LanguageParam::Code("locale"), None, true, None)]
    #[case::code_or_user(LanguageParam::CodeOrUser, SPANISH, true, Some(("_locale", "es")))]
    #[case::code_or_user_without_a_language(LanguageParam::CodeOrUser, None, true, Some(("_locale", "user")))]
    #[case::code_or_user_without_either(LanguageParam::CodeOrUser, None, false, None)]
    #[case::user(LanguageParam::User, SPANISH, true, Some(("_locale", "user")))]
    #[case::user_turned_off(LanguageParam::User, SPANISH, false, None)]
    fn sends_the_language_then_the_users_then_nothing(
        #[case] param: LanguageParam,
        #[case] language: Option<WPComLanguage>,
        #[case] falls_back_to_user_language: bool,
        #[case] expected: Option<(&str, &str)>,
    ) {
        let preference = WpLanguagePreference {
            language,
            falls_back_to_user_language,
        };
        assert_eq!(param.query_pair(preference), expected);
    }

    fn provider(language: Option<WPComLanguage>) -> Option<Arc<dyn WpLanguageProvider>> {
        Some(Arc::new(WpLanguagePreference::new(language)))
    }

    fn query(url: ApiEndpointUrl) -> Option<String> {
        let url = Url::parse(url.as_str()).expect("the endpoint built it from a URL");
        url.query().map(str::to_string)
    }

    fn self_hosted() -> Arc<dyn ApiUrlResolver> {
        let api_root = ParsedUrl::parse("https://example.com/wp-json").expect("a valid URL");
        Arc::new(WpOrgSiteApiUrlResolver::new(api_root.into()))
    }

    fn on_wp_com() -> Arc<dyn ApiUrlResolver> {
        Arc::new(WpComDotOrgApiUrlResolver::new(
            "12345".to_string(),
            WpComBaseUrl::Production,
        ))
    }

    #[rstest]
    #[case::self_hosted(self_hosted(), SPANISH, "_locale=user")]
    #[case::self_hosted_without_a_language(self_hosted(), None, "_locale=user")]
    #[case::on_wp_com(on_wp_com(), SPANISH, "_locale=es")]
    #[case::on_wp_com_without_a_language(on_wp_com(), None, "_locale=user")]
    fn wp_v2_depends_on_where_the_site_is(
        #[case] resolver: Arc<dyn ApiUrlResolver>,
        #[case] language: Option<WPComLanguage>,
        #[case] expected: &str,
    ) {
        let endpoint = PluginsRequestEndpoint::with_language_provider(resolver, provider(language));
        assert_eq!(query(endpoint.create()).as_deref(), Some(expected));
    }

    /// WordPress.com would answer with the language that was asked for, in place of the site's.
    #[rstest]
    #[case::self_hosted(self_hosted())]
    #[case::on_wp_com(on_wp_com())]
    fn site_info_is_asked_for_without_a_language(#[case] resolver: Arc<dyn ApiUrlResolver>) {
        let endpoint =
            AbilitiesRequestEndpoint::with_language_provider(resolver, provider(SPANISH));
        let url = endpoint.run_get_site_info(&Default::default());
        assert!(!url.as_str().contains("_locale"), "{}", url.as_str());
    }

    #[test]
    fn jetpack_on_the_site_reads_the_users_language() {
        let endpoint =
            ConnectionRequestEndpoint::with_language_provider(self_hosted(), provider(SPANISH));
        assert_eq!(
            query(endpoint.connection()).as_deref(),
            Some("_locale=user")
        );
    }

    #[rstest]
    #[case::with_a_language(SPANISH, Some("locale=es"), Some("_locale=es"))]
    #[case::without_a_language(None, None, Some("_locale=user"))]
    fn wp_com_namespaces(
        #[case] language: Option<WPComLanguage>,
        #[case] rest_v1_1: Option<&str>,
        #[case] wpcom_v2: Option<&str>,
    ) {
        let resolver = || Arc::new(WpComApiClientInternalUrlResolver::default());
        let domains =
            DomainsRequestEndpoint::with_language_provider(resolver(), provider(language));
        let segments =
            SegmentsRequestEndpoint::with_language_provider(resolver(), provider(language));
        assert_eq!(
            query(domains.site_domains(&WpComSiteId(12345))).as_deref(),
            rest_v1_1
        );
        assert_eq!(query(segments.list()).as_deref(), wpcom_v2);
    }

    /// These endpoints read `_locale` themselves, and take `user` for a language's code.
    #[rstest]
    #[case::with_a_language(SPANISH, Some("_locale=es"))]
    #[case::without_a_language(None, None)]
    fn endpoints_that_only_understand_a_code(
        #[case] language: Option<WPComLanguage>,
        #[case] expected: Option<&str>,
    ) {
        let resolver = || Arc::new(WpComApiClientInternalUrlResolver::default());
        let posts =
            ReaderPostsRequestEndpoint::with_language_provider(resolver(), provider(language));
        let languages =
            LanguagesRequestEndpoint::with_language_provider(resolver(), provider(language));
        assert_eq!(query(languages.get()).as_deref(), expected);
        for url in [
            posts.tag_posts(
                &ReaderTagSlug("photography".to_string()),
                &Default::default(),
            ),
            posts.tags_posts(&Default::default()),
            posts.discover(&Default::default()),
            posts.first_posts(&Default::default()),
        ] {
            assert_eq!(
                query(url).filter(|query| !query.is_empty()).as_deref(),
                expected
            );
        }
    }
}
