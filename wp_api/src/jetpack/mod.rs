use crate::{
    language::LanguageParam,
    request::endpoint::{ApiUrlResolver, AsNamespace},
};

pub mod client;
pub mod connection;
pub mod endpoint;
pub mod videopress;

pub(crate) struct JetpackNamespace();

impl AsNamespace for JetpackNamespace {
    fn namespace_value(&self) -> &'static str {
        "/jetpack/v4"
    }

    fn language_param(&self, api_url_resolver: &dyn ApiUrlResolver) -> LanguageParam {
        LanguageParam::for_site_rest_api(api_url_resolver)
    }
}
