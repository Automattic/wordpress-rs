//! Golden URL table: for each of the 46 endpoint modules in
//! `request::endpoint`, one representative URL builder is checked on a *plain
//! permalinks* site — i.e. when the API root is the `?rest_route=` query form
//! rather than `…/wp-json/`. Each test drives the endpoint's real URL builder
//! (the same code path the typed client uses) through a `rest_route`-seeded
//! [`WpOrgSiteApiUrlResolver`] and compares the built URL against a hard-coded
//! expected string. Other builders in the same module, and the self-hosted
//! Jetpack endpoints (built by the Jetpack client), aren't covered here.
//!
//! `?rest_route=` requests are accepted by WordPress regardless of a site's
//! permalink setting, so this table also documents the exact URL each endpoint
//! hits on a plain-permalink site. The `// wp-json form:` comment on each case
//! is the equivalent pretty-permalink path, relative to the namespace (`/wp/v2`
//! unless the comment says otherwise). Most `*_endpoint.rs` modules assert that
//! form in their own tests, but `api_root`, `navigation_autosaves`,
//! `navigation_revisions`, `navigations`, `taxonomies`, `widgets` and
//! `wp_block_editor` have none. Of those, `navigations`, `taxonomies`,
//! `widgets` and `wp_block_editor` are also checked against the server in
//! `index_self_href_url_tests`; for the other three, this table is the only URL
//! check.

use super::abilities_endpoint::AbilitiesRequestEndpoint;
use super::api_root_endpoint::ApiRootRequestEndpoint;
use super::application_passwords_endpoint::ApplicationPasswordsRequestEndpoint;
use super::block_autosaves_endpoint::BlockAutosavesRequestEndpoint;
use super::block_directory_endpoint::BlockDirectoryRequestEndpoint;
use super::block_pattern_categories_endpoint::BlockPatternCategoriesRequestEndpoint;
use super::block_patterns_endpoint::BlockPatternsRequestEndpoint;
use super::block_renderer_endpoint::BlockRendererRequestEndpoint;
use super::block_revisions_endpoint::BlockRevisionsRequestEndpoint;
use super::block_types_endpoint::BlockTypesRequestEndpoint;
use super::blocks_endpoint::BlocksRequestEndpoint;
use super::comments_endpoint::CommentsRequestEndpoint;
use super::global_styles_endpoint::GlobalStylesRequestEndpoint;
use super::global_styles_revisions_endpoint::GlobalStylesRevisionsRequestEndpoint;
use super::media_endpoint::MediaRequestEndpoint;
use super::menu_locations_endpoint::MenuLocationsRequestEndpoint;
use super::nav_menu_item_autosaves_endpoint::NavMenuItemAutosavesRequestEndpoint;
use super::nav_menu_items_endpoint::NavMenuItemsRequestEndpoint;
use super::nav_menus_endpoint::NavMenusRequestEndpoint;
use super::navigation_autosaves_endpoint::NavigationAutosavesRequestEndpoint;
use super::navigation_revisions_endpoint::NavigationRevisionsRequestEndpoint;
use super::navigations_endpoint::NavigationsRequestEndpoint;
use super::pattern_directory_endpoint::PatternDirectoryRequestEndpoint;
use super::plugins_endpoint::PluginsRequestEndpoint;
use super::post_autosaves_endpoint::AutosavesRequestEndpoint;
use super::post_revisions_endpoint::PostRevisionsRequestEndpoint;
use super::post_statuses_endpoint::PostStatusesRequestEndpoint;
use super::post_types_endpoint::PostTypesRequestEndpoint;
use super::posts_endpoint::PostEndpointType;
use super::posts_endpoint::PostsRequestEndpoint;
use super::search_endpoint::SearchRequestEndpoint;
use super::sidebars_endpoint::SidebarsRequestEndpoint;
use super::site_settings_endpoint::SiteSettingsRequestEndpoint;
use super::taxonomies_endpoint::TaxonomiesRequestEndpoint;
use super::template_autosaves_endpoint::TemplateAutosavesRequestEndpoint;
use super::template_part_autosaves_endpoint::TemplatePartAutosavesRequestEndpoint;
use super::template_part_revisions_endpoint::TemplatePartRevisionsRequestEndpoint;
use super::template_parts_endpoint::TemplatePartsRequestEndpoint;
use super::template_revisions_endpoint::TemplateRevisionsRequestEndpoint;
use super::templates_endpoint::TemplatesRequestEndpoint;
use super::terms_endpoint::TermEndpointType;
use super::terms_endpoint::TermsRequestEndpoint;
use super::themes_endpoint::ThemesRequestEndpoint;
use super::users_endpoint::UsersRequestEndpoint;
use super::widget_types_endpoint::WidgetTypesRequestEndpoint;
use super::widgets_endpoint::WidgetsRequestEndpoint;
use super::wp_block_editor_endpoint::WpBlockEditorRequestEndpoint;
use super::wp_site_health_tests_endpoint::WpSiteHealthTestsRequestEndpoint;
use super::{ApiUrlResolver, WpOrgSiteApiUrlResolver};
use crate::abilities::{AbilityGetSiteInfoField, AbilityGetSiteInfoParams};
use crate::block_directory::BlockDirectorySearchParams;
use crate::block_renderer::BlockName;
use crate::block_revisions::BlockRevisionListParams;
use crate::blocks::BlockId;
use crate::blocks::BlockListParams;
use crate::comments::CommentListParams;
use crate::global_styles::GlobalStylesId;
use crate::global_styles_revisions::GlobalStylesRevisionListParams;
use crate::media::MediaListParams;
use crate::nav_menu_items::NavMenuItemId;
use crate::nav_menus::NavMenuId;
use crate::navigation_revisions::NavigationRevisionListParams;
use crate::navigations::NavigationId;
use crate::navigations::NavigationListParams;
use crate::parsed_url::ParsedUrl;
use crate::pattern_directory::PatternDirectoryCategoryId;
use crate::pattern_directory::PatternDirectoryListParams;
use crate::post_revisions::PostRevisionId;
use crate::posts::PostId;
use crate::posts::PostListParams;
use crate::search_results::SearchListParams;
use crate::taxonomies::TaxonomyListParams;
use crate::template_part_revisions::TemplatePartRevisionId;
use crate::template_parts::TemplatePartId;
use crate::template_revisions::TemplateRevisionId;
use crate::templates::TemplateId;
use crate::terms::TermId;
use crate::themes::ThemeStylesheet;
use crate::users::UserId;
use crate::widgets::WidgetListParams;
use crate::wp_block_editor::WpBlockEditorSettingsContext;
use crate::wp_block_editor::WpBlockEditorSettingsParams;
use crate::wp_site_health_tests::SparseWpSiteHealthTestField;
use std::sync::Arc;

/// A resolver seeded with the plain-permalinks (`?rest_route=/`) API root, on
/// the same `example.com` host the `wp-json` fixture uses.
fn resolver() -> Arc<dyn ApiUrlResolver> {
    Arc::new(WpOrgSiteApiUrlResolver::new(
        ParsedUrl::parse("https://example.com/index.php?rest_route=/")
            .expect("valid url")
            .into(),
    ))
}

#[test]
fn abilities() {
    let endpoint = AbilitiesRequestEndpoint::new(resolver());
    // wp-json form: (/wp-abilities/v1) /abilities/core/get-site-info/run?input[fields][]=version
    assert_eq!(
        endpoint
            .run_get_site_info(&AbilityGetSiteInfoParams {
                fields: vec![AbilityGetSiteInfoField::Version],
            })
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp-abilities%2Fv1%2Fabilities%2Fcore%2Fget-site-info%2Frun&input%5Bfields%5D%5B%5D=version",
    );
}

#[test]
fn api_root() {
    let endpoint = ApiRootRequestEndpoint::new(resolver());
    // wp-json form: https://example.com/wp-json
    assert_eq!(
        endpoint.get().as_str(),
        "https://example.com/index.php?rest_route=%2F",
    );
}

#[test]
fn application_passwords() {
    let endpoint = ApplicationPasswordsRequestEndpoint::new(resolver());
    // wp-json form: /users/2/application-passwords?context=edit
    assert_eq!(
        endpoint.list_with_edit_context(&UserId(2)).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fusers%2F2%2Fapplication-passwords&context=edit",
    );
}

#[test]
fn block_autosaves() {
    let endpoint = BlockAutosavesRequestEndpoint::new(resolver());
    // wp-json form: /blocks/42/autosaves?context=edit
    assert_eq!(
        endpoint.list_with_edit_context(&BlockId(42)).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblocks%2F42%2Fautosaves&context=edit",
    );
}

#[test]
fn block_directory() {
    let endpoint = BlockDirectoryRequestEndpoint::new(resolver());
    // wp-json form: /block-directory/search?term=coblocks
    assert_eq!(
        endpoint
            .search(&BlockDirectorySearchParams::new("coblocks".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblock-directory%2Fsearch&term=coblocks",
    );
}

#[test]
fn block_pattern_categories() {
    let endpoint = BlockPatternCategoriesRequestEndpoint::new(resolver());
    // wp-json form: /block-patterns/categories?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblock-patterns%2Fcategories&context=edit",
    );
}

#[test]
fn block_patterns() {
    let endpoint = BlockPatternsRequestEndpoint::new(resolver());
    // wp-json form: /block-patterns/patterns?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblock-patterns%2Fpatterns&context=edit",
    );
}

#[test]
fn block_renderer() {
    let endpoint = BlockRendererRequestEndpoint::new(resolver());
    // wp-json form: /block-renderer/core/paragraph?context=edit
    assert_eq!(
        endpoint
            .render(&BlockName("core/paragraph".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblock-renderer%2Fcore%2Fparagraph&context=edit",
    );
}

#[test]
fn block_revisions() {
    let endpoint = BlockRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /blocks/42/revisions?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&BlockId(42), &BlockRevisionListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblocks%2F42%2Frevisions&context=edit",
    );
}

#[test]
fn block_types() {
    let endpoint = BlockTypesRequestEndpoint::new(resolver());
    // wp-json form: /block-types?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblock-types&context=edit",
    );
}

#[test]
fn blocks() {
    let endpoint = BlocksRequestEndpoint::new(resolver());
    // wp-json form: /blocks?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&BlockListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fblocks&context=edit",
    );
}

#[test]
fn comments() {
    let endpoint = CommentsRequestEndpoint::new(resolver());
    // wp-json form: /comments?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&CommentListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fcomments&context=edit",
    );
}

#[test]
fn global_styles() {
    let endpoint = GlobalStylesRequestEndpoint::new(resolver());
    // wp-json form: /global-styles/42?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&GlobalStylesId(42))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fglobal-styles%2F42&context=edit",
    );
}

#[test]
fn global_styles_revisions() {
    let endpoint = GlobalStylesRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /global-styles/42/revisions?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(
                &GlobalStylesId(42),
                &GlobalStylesRevisionListParams::default()
            )
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fglobal-styles%2F42%2Frevisions&context=edit",
    );
}

#[test]
fn media() {
    let endpoint = MediaRequestEndpoint::new(resolver());
    // wp-json form: /media?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&MediaListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fmedia&context=edit",
    );
}

#[test]
fn menu_locations() {
    let endpoint = MenuLocationsRequestEndpoint::new(resolver());
    // wp-json form: /menu-locations?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fmenu-locations&context=edit",
    );
}

#[test]
fn nav_menu_item_autosaves() {
    let endpoint = NavMenuItemAutosavesRequestEndpoint::new(resolver());
    // wp-json form: /menu-items/777/autosaves?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&NavMenuItemId(777))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fmenu-items%2F777%2Fautosaves&context=edit",
    );
}

#[test]
fn nav_menu_items() {
    let endpoint = NavMenuItemsRequestEndpoint::new(resolver());
    // wp-json form: /menu-items/54?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&NavMenuItemId(54))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fmenu-items%2F54&context=edit",
    );
}

#[test]
fn nav_menus() {
    let endpoint = NavMenusRequestEndpoint::new(resolver());
    // wp-json form: /menus/54?context=edit
    assert_eq!(
        endpoint.retrieve_with_edit_context(&NavMenuId(54)).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fmenus%2F54&context=edit",
    );
}

#[test]
fn navigation_autosaves() {
    let endpoint = NavigationAutosavesRequestEndpoint::new(resolver());
    // wp-json form: /navigation/54/autosaves?context=edit
    assert_eq!(
        endpoint.list_with_edit_context(&NavigationId(54)).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fnavigation%2F54%2Fautosaves&context=edit",
    );
}

#[test]
fn navigation_revisions() {
    let endpoint = NavigationRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /navigation/54/revisions?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&NavigationId(54), &NavigationRevisionListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fnavigation%2F54%2Frevisions&context=edit",
    );
}

#[test]
fn navigations() {
    let endpoint = NavigationsRequestEndpoint::new(resolver());
    // wp-json form: /navigation?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&NavigationListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fnavigation&context=edit",
    );
}

#[test]
fn pattern_directory() {
    let endpoint = PatternDirectoryRequestEndpoint::new(resolver());
    let params = PatternDirectoryListParams {
        per_page: Some(10),
        category: Some(PatternDirectoryCategoryId(5)),
        ..Default::default()
    };
    // wp-json form: /pattern-directory/patterns?context=view&per_page=10&category=5
    assert_eq!(
        endpoint.list_with_view_context(&params).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fpattern-directory%2Fpatterns&context=view&per_page=10&category=5",
    );
}

#[test]
fn plugins() {
    let endpoint = PluginsRequestEndpoint::new(resolver());
    // wp-json form: /plugins/hello-dolly/hello?context=view
    assert_eq!(
        endpoint
            .retrieve_with_view_context(&crate::PluginSlug::new("hello-dolly/hello".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fplugins%2Fhello-dolly%2Fhello&context=view",
    );
}

#[test]
fn post_autosaves() {
    let endpoint = AutosavesRequestEndpoint::new(resolver());
    // wp-json form: /posts/777/autosaves?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&PostEndpointType::Posts, &PostId(777))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fposts%2F777%2Fautosaves&context=edit",
    );
}

#[test]
fn post_revisions() {
    let endpoint = PostRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /posts/777/revisions/888?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(
                &PostEndpointType::Posts,
                &PostId(777),
                &PostRevisionId(888)
            )
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fposts%2F777%2Frevisions%2F888&context=edit",
    );
}

#[test]
fn post_statuses() {
    let endpoint = PostStatusesRequestEndpoint::new(resolver());
    // wp-json form: /statuses?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fstatuses&context=edit",
    );
}

#[test]
fn post_types() {
    let endpoint = PostTypesRequestEndpoint::new(resolver());
    // wp-json form: /types?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftypes&context=edit",
    );
}

#[test]
fn posts() {
    let endpoint = PostsRequestEndpoint::new(resolver());
    // wp-json form: /posts?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&PostEndpointType::Posts, &PostListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fposts&context=edit",
    );
}

#[test]
fn search() {
    let endpoint = SearchRequestEndpoint::new(resolver());
    // wp-json form: /search?context=embed
    assert_eq!(
        endpoint
            .list_with_embed_context(&SearchListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fsearch&context=embed",
    );
}

#[test]
fn sidebars() {
    let endpoint = SidebarsRequestEndpoint::new(resolver());
    // wp-json form: /sidebars?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fsidebars&context=edit",
    );
}

#[test]
fn site_settings() {
    let endpoint = SiteSettingsRequestEndpoint::new(resolver());
    // wp-json form: /settings?context=edit
    assert_eq!(
        endpoint.retrieve_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fsettings&context=edit",
    );
}

#[test]
fn taxonomies() {
    let endpoint = TaxonomiesRequestEndpoint::new(resolver());
    // wp-json form: /taxonomies?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&TaxonomyListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftaxonomies&context=edit",
    );
}

#[test]
fn template_autosaves() {
    let endpoint = TemplateAutosavesRequestEndpoint::new(resolver());
    // wp-json form: /templates/foo/autosaves?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&TemplateId("foo".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplates%2Ffoo%2Fautosaves&context=edit",
    );
}

#[test]
fn template_part_autosaves() {
    let endpoint = TemplatePartAutosavesRequestEndpoint::new(resolver());
    // wp-json form: /template-parts/foo/autosaves?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&TemplatePartId("foo".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplate-parts%2Ffoo%2Fautosaves&context=edit",
    );
}

#[test]
fn template_part_revisions() {
    let endpoint = TemplatePartRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /template-parts/foo/revisions/42?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(
                &TemplatePartId("foo".to_string()),
                &TemplatePartRevisionId(42)
            )
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplate-parts%2Ffoo%2Frevisions%2F42&context=edit",
    );
}

#[test]
fn template_parts() {
    let endpoint = TemplatePartsRequestEndpoint::new(resolver());
    // wp-json form: /template-parts/foo?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&TemplatePartId("foo".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplate-parts%2Ffoo&context=edit",
    );
}

#[test]
fn template_revisions() {
    let endpoint = TemplateRevisionsRequestEndpoint::new(resolver());
    // wp-json form: /templates/foo/revisions/42?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&TemplateId("foo".to_string()), &TemplateRevisionId(42))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplates%2Ffoo%2Frevisions%2F42&context=edit",
    );
}

#[test]
fn templates() {
    let endpoint = TemplatesRequestEndpoint::new(resolver());
    // wp-json form: /templates/foo?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&TemplateId("foo".to_string()))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Ftemplates%2Ffoo&context=edit",
    );
}

#[test]
fn terms() {
    let endpoint = TermsRequestEndpoint::new(resolver());
    // wp-json form: /categories/54?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&TermEndpointType::Categories, &TermId(54))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fcategories%2F54&context=edit",
    );
}

#[test]
fn themes() {
    let endpoint = ThemesRequestEndpoint::new(resolver());
    // wp-json form: /themes/foo?context=edit
    assert_eq!(
        endpoint
            .retrieve_with_edit_context(&ThemeStylesheet::from("foo"))
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fthemes%2Ffoo&context=edit",
    );
}

#[test]
fn users() {
    let endpoint = UsersRequestEndpoint::new(resolver());
    // wp-json form: /users?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&crate::UserListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fusers&context=edit",
    );
}

#[test]
fn widget_types() {
    let endpoint = WidgetTypesRequestEndpoint::new(resolver());
    // wp-json form: /widget-types?context=edit
    assert_eq!(
        endpoint.list_with_edit_context().as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fwidget-types&context=edit",
    );
}

#[test]
fn widgets() {
    let endpoint = WidgetsRequestEndpoint::new(resolver());
    // wp-json form: /widgets?context=edit
    assert_eq!(
        endpoint
            .list_with_edit_context(&WidgetListParams::default())
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp%2Fv2%2Fwidgets&context=edit",
    );
}

#[test]
fn wp_block_editor() {
    let endpoint = WpBlockEditorRequestEndpoint::new(resolver());
    let params = WpBlockEditorSettingsParams {
        context: Some(WpBlockEditorSettingsContext::WidgetsEditor),
    };
    // wp-json form (`/wp-block-editor/v1`): /settings?context=widgets-editor
    assert_eq!(
        endpoint.retrieve_settings(&params).as_str(),
        "https://example.com/index.php?rest_route=%2Fwp-block-editor%2Fv1%2Fsettings&context=widgets-editor",
    );
}

#[test]
fn wp_site_health_tests() {
    let endpoint = WpSiteHealthTestsRequestEndpoint::new(resolver());
    // wp-json form (`/wp-site-health/v1`): /tests/background-updates?_fields=actions%2Cbadge
    assert_eq!(
        endpoint
            .filter_background_updates(&[
                SparseWpSiteHealthTestField::Actions,
                SparseWpSiteHealthTestField::Badge
            ])
            .as_str(),
        "https://example.com/index.php?rest_route=%2Fwp-site-health%2Fv1%2Ftests%2Fbackground-updates&_fields=actions%2Cbadge",
    );
}
