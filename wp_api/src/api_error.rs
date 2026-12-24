use crate::cloudflare::{CloudflareErrorKind, CloudflareErrorResponse};
use crate::request::WpRedirect;
use crate::request::{
    HttpAuthMethod, HttpAuthMethodParsingError, RequestMethod, WpNetworkResponse,
};
use serde::Deserialize;
use wp_localization::{MessageBundle, WpMessages, WpSupportsLocalization};
use wp_localization_macro::WpDeriveLocalizable;

pub trait ParsedRequestError
where
    Self: Sized,
{
    fn try_parse(response: &WpNetworkResponse) -> Option<Self>;
    fn as_parse_error(
        reason: String,
        response: String,
        request_url: String,
        request_method: RequestMethod,
    ) -> Self;
}

pub trait MaybeWpError {
    fn wp_error_code(&self) -> Option<&WpErrorCode>;

    fn is_unauthorized_error(&self) -> Option<bool>;
}

#[derive(Debug, PartialEq, Eq, thiserror::Error, uniffi::Error, WpDeriveLocalizable)]
pub enum WpApiError {
    InvalidHttpStatusCode {
        status_code: u32,
        request_url: String,
        request_method: RequestMethod,
    },
    RequestExecutionFailed {
        status_code: Option<u32>,
        redirects: Option<Vec<WpRedirect>>,
        reason: RequestExecutionErrorReason,
        request_url: String,
        request_method: RequestMethod,
    },
    MediaFileNotFound {
        file_path: String,
    },
    /// A media file that exists but could not be read while its multipart body was
    /// being serialized. See [`RequestExecutionError::MediaFileUnreadable`].
    MediaFileUnreadable {
        file_path: String,
    },
    ResponseParsingError {
        reason: String,
        response: String,
        request_url: String,
        request_method: RequestMethod,
    },
    SiteUrlParsingError {
        reason: String,
    },
    UnknownError {
        status_code: u32,
        response: String,
        request_url: String,
        request_method: RequestMethod,
    },
    WpError {
        error_code: WpErrorCode,
        error_message: String,
        status_code: u32,
        response: String,
        request_url: String,
        request_method: RequestMethod,
    },
}

impl WpApiError {
    pub fn status_code(&self) -> Option<u32> {
        match self {
            WpApiError::InvalidHttpStatusCode { status_code, .. }
            | WpApiError::UnknownError { status_code, .. }
            | WpApiError::WpError { status_code, .. } => Some(*status_code),
            WpApiError::RequestExecutionFailed { status_code, .. } => *status_code,
            WpApiError::MediaFileNotFound { .. }
            | WpApiError::MediaFileUnreadable { .. }
            | WpApiError::ResponseParsingError { .. }
            | WpApiError::SiteUrlParsingError { .. } => None,
        }
    }
}

impl MaybeWpError for WpApiError {
    fn wp_error_code(&self) -> Option<&WpErrorCode> {
        match self {
            WpApiError::WpError { error_code, .. } => Some(error_code),
            _ => None,
        }
    }

    fn is_unauthorized_error(&self) -> Option<bool> {
        self.wp_error_code().map(|e| e.is_unauthorized())
    }
}

impl<T, E> MaybeWpError for Result<T, E>
where
    E: MaybeWpError,
{
    fn wp_error_code(&self) -> Option<&WpErrorCode> {
        if let Err(e) = self {
            e.wp_error_code()
        } else {
            None
        }
    }

    fn is_unauthorized_error(&self) -> Option<bool> {
        self.wp_error_code().map(|e| e.is_unauthorized())
    }
}

impl WpSupportsLocalization for WpApiError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            WpApiError::InvalidHttpStatusCode { status_code, .. } => {
                WpMessages::invalid_http_status_code(status_code)
            }
            WpApiError::RequestExecutionFailed { reason, .. } => reason.message_bundle(),
            WpApiError::MediaFileNotFound { file_path } => {
                WpMessages::media_file_not_found(file_path)
            }
            WpApiError::MediaFileUnreadable { file_path } => {
                WpMessages::media_file_unreadable(file_path)
            }
            WpApiError::ResponseParsingError { reason, .. } => {
                WpMessages::response_parsing_error(reason)
            }
            WpApiError::SiteUrlParsingError { .. } => WpMessages::url_parsing_error(),
            // A 413 that isn't a `WpError` comes from the web server or a proxy in front of the
            // site (nginx, Cloudflare), not from WordPress, so its HTML body has nothing useful to
            // show. It's almost always a media upload over the server's request size limit.
            WpApiError::UnknownError {
                status_code: 413, ..
            } => WpMessages::request_body_too_large_error(),
            WpApiError::UnknownError { .. } => WpMessages::wp_api_error_generic_error(),
            WpApiError::WpError { error_message, .. } => {
                WpMessages::site_error_message(error_message)
            }
        }
    }
}

impl ParsedRequestError for WpApiError {
    fn try_parse(response: &WpNetworkResponse) -> Option<Self> {
        let request_url = response.request_url.0.clone();
        let request_method = response.request_method.clone();
        if let Some(wp_error) = WpError::try_parse(&response.body) {
            Some(Self::WpError {
                error_code: wp_error.code,
                error_message: wp_error.message,
                status_code: response.status_code,
                response: response.body_as_string(),
                request_url,
                request_method,
            })
        } else {
            if let Some(reason) = RequestExecutionErrorReason::try_from_response(response) {
                return Some(WpApiError::RequestExecutionFailed {
                    status_code: Some(response.status_code),
                    redirects: None,
                    reason,
                    request_url,
                    request_method,
                });
            }

            match http::StatusCode::from_u16(response.status_code as u16) {
                Ok(status) => {
                    if status.is_client_error() || status.is_server_error() {
                        Some(Self::UnknownError {
                            status_code: response.status_code,
                            response: response.body_as_string(),
                            request_url,
                            request_method,
                        })
                    } else {
                        None
                    }
                }
                Err(_) => Some(WpApiError::InvalidHttpStatusCode {
                    status_code: response.status_code,
                    request_url,
                    request_method,
                }),
            }
        }
    }

    fn as_parse_error(
        reason: String,
        response: String,
        request_url: String,
        request_method: RequestMethod,
    ) -> Self {
        Self::ResponseParsingError {
            reason,
            response,
            request_url,
            request_method,
        }
    }
}

// This type is used to parse the API errors. It then gets converted to `WpApiError::WpError`.
#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct WpError {
    /// The WordPress REST API sends the code as `code`; WordPress.com REST
    /// v1.x sends it as `error`. Codes only the latter uses land in
    /// [`WpErrorCode::CustomError`].
    #[serde(alias = "error")]
    pub code: WpErrorCode,
    pub message: String,
}

impl WpError {
    pub fn try_parse(response_body: &[u8]) -> Option<Self> {
        serde_json::from_slice::<WpError>(response_body).ok()
    }

    pub fn try_parse_from_file(file: std::fs::File) -> Option<Self> {
        serde_json::from_reader(file).ok()
    }
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq, uniffi::Error)]
pub enum WpErrorCode {
    #[serde(rename = "rest_already_trashed")]
    AlreadyTrashed,
    #[serde(rename = "rest_application_password_not_found")]
    ApplicationPasswordNotFound,
    #[serde(rename = "block_cannot_read")]
    BlockCannotRead,
    #[serde(rename = "rest_block_directory_cannot_view")]
    BlockDirectoryCannotView,
    #[serde(rename = "block_invalid")]
    BlockInvalid,
    #[serde(rename = "rest_block_type_cannot_view")]
    BlockTypeCannotView,
    #[serde(rename = "rest_block_type_invalid")]
    BlockTypeInvalid,
    #[serde(rename = "rest_cannot_create")]
    CannotCreate,
    #[serde(rename = "rest_cannot_create_application_passwords")]
    CannotCreateApplicationPasswords,
    #[serde(rename = "rest_cannot_create_user")]
    CannotCreateUser,
    #[serde(rename = "rest_cannot_delete")]
    CannotDelete,
    #[serde(rename = "rest_cannot_delete_active_plugin")]
    CannotDeleteActivePlugin,
    #[serde(rename = "rest_cannot_delete_application_password")]
    CannotDeleteApplicationPassword,
    #[serde(rename = "rest_cannot_delete_application_passwords")]
    CannotDeleteApplicationPasswords,
    #[serde(rename = "rest_cannot_edit")]
    CannotEdit,
    #[serde(rename = "rest_cannot_edit_application_password")]
    CannotEditApplicationPassword,
    #[serde(rename = "rest_cannot_edit_roles")]
    CannotEditRoles,
    #[serde(rename = "rest_cannot_install_plugin")]
    CannotInstallPlugin,
    #[serde(rename = "rest_cannot_introspect_app_password_for_non_authenticated_user")]
    CannotIntrospectAppPasswordForNonAuthenticatedUser,
    #[serde(rename = "rest_cannot_list_application_passwords")]
    CannotListApplicationPasswords,
    #[serde(rename = "rest_cannot_manage_plugins")]
    CannotManagePlugins,
    #[serde(rename = "rest_cannot_manage_templates")]
    CannotManageTemplates,
    #[serde(rename = "rest_cannot_manage_widgets")]
    CannotManageWidgets,
    #[serde(rename = "rest_cannot_read")]
    CannotRead,
    #[serde(rename = "rest_cannot_read_application_password")]
    CannotReadApplicationPassword,
    #[serde(rename = "rest_cannot_read_post")]
    CannotReadPost,
    #[serde(rename = "rest_cannot_read_status")]
    CannotReadStatus,
    #[serde(rename = "rest_cannot_update")]
    CannotUpdate,
    #[serde(rename = "rest_cannot_view")]
    CannotView,
    #[serde(rename = "rest_cannot_view_active_theme")]
    CannotViewActiveTheme,
    #[serde(rename = "rest_cannot_view_plugin")]
    CannotViewPlugin,
    #[serde(rename = "rest_cannot_view_plugins")]
    CannotViewPlugins,
    #[serde(rename = "rest_cannot_view_themes")]
    CannotViewThemes,
    #[serde(rename = "comment_author_column_length")]
    CommentAuthorColumnLength,
    #[serde(rename = "rest_comment_author_data_required")]
    CommentAuthorDataRequired,
    #[serde(rename = "comment_author_email_column_length")]
    CommentAuthorEmailColumnLength,
    #[serde(rename = "rest_comment_author_invalid")]
    CommentAuthorInvalid,
    #[serde(rename = "comment_author_url_column_length")]
    CommentAuthorUrlColumnLength,
    #[serde(rename = "rest_comment_closed")]
    CommentClosed,
    #[serde(rename = "comment_content_column_length")]
    ContentColumnLength,
    #[serde(rename = "rest_comment_content_invalid")]
    CommentContentInvalid,
    #[serde(rename = "rest_comment_draft_post")]
    CommentDraftPost,
    #[serde(rename = "rest_comment_invalid_author")]
    CommentInvalidAuthor,
    #[serde(rename = "rest_comment_invalid_author_ip")]
    CommentInvalidAuthorIp,
    #[serde(rename = "rest_comment_invalid_id")]
    CommentInvalidId,
    #[serde(rename = "rest_comment_invalid_post_id")]
    CommentInvalidPostId,
    #[serde(rename = "rest_comment_invalid_status")]
    CommentInvalidStatus,
    #[serde(rename = "rest_comment_trash_post")]
    CommentTrashPost,
    #[serde(rename = "empty_content")]
    EmptyContent,
    #[serde(rename = "rest_forbidden")]
    Forbidden,
    #[serde(rename = "rest_forbidden_context")]
    ForbiddenContext,
    #[serde(rename = "rest_forbidden_param")]
    ForbiddenParam,
    #[serde(rename = "rest_forbidden_orderby")]
    ForbiddenOrderBy,
    #[serde(rename = "rest_forbidden_who")]
    ForbiddenWho,
    #[serde(rename = "rest_invalid_author")]
    InvalidAuthor,
    #[serde(rename = "rest_invalid_field")]
    InvalidField,
    #[serde(rename = "rest_invalid_menu_location")]
    InvalidMenuLocation,
    #[serde(rename = "rest_invalid_param")]
    InvalidParam,
    #[serde(rename = "rest_invalid_template")]
    InvalidTemplate,
    #[serde(rename = "rest_invalid_widget")]
    InvalidWidget,
    #[serde(rename = "menu_exists")]
    MenuExists,
    #[serde(rename = "rest_menu_location_invalid")]
    MenuLocationInvalid,
    /// No route matched the request — WordPress's generic answer for any route
    /// it doesn't have registered.
    ///
    /// Notably, it is what the Abilities API's run route answers on WordPress
    /// before 6.9, which has no `wp-abilities/v1` namespace at all. Don't read
    /// it as "the site is older than 6.9" on its own, though: any unregistered
    /// route on any version answers the same way.
    #[serde(rename = "rest_no_route")]
    NoRoute,
    #[serde(rename = "rest_no_search_term_defined")]
    NoSearchTermDefined,
    #[serde(rename = "rest_orderby_include_missing_include")]
    OrderbyIncludeMissingInclude,
    #[serde(rename = "rest_pattern_directory_cannot_view")]
    PatternDirectoryCannotView,
    #[serde(rename = "rest_plugin_not_found")]
    PluginNotFound,
    #[serde(rename = "rest_post_incorrect_password")]
    PostIncorrectPassword,
    #[serde(rename = "rest_post_invalid_id")]
    PostInvalidId,
    #[serde(rename = "rest_post_invalid_page_number")]
    PostInvalidPageNumber,
    #[serde(rename = "rest_post_invalid_parent")]
    PostInvalidParent,
    #[serde(rename = "rest_post_invalid_type")]
    PostInvalidType,
    #[serde(rename = "rest_post_no_autosave")]
    PostNoAutosave,
    #[serde(rename = "rest_revision_invalid_offset_number")]
    RevisionInvalidOffsetNumber,
    #[serde(rename = "rest_revision_invalid_page_number")]
    RevisionInvalidPageNumber,
    #[serde(rename = "rest_sidebar_not_found")]
    SidebarNotFound,
    #[serde(rename = "rest_status_invalid")]
    StatusInvalid,
    #[serde(rename = "rest_taxonomy_invalid")]
    TaxonomyInvalid,
    #[serde(rename = "rest_template_not_found")]
    TemplateNotFound,
    #[serde(rename = "rest_term_invalid")]
    TermInvalid,
    #[serde(rename = "rest_title_required")]
    TitleRequired,
    #[serde(rename = "rest_term_invalid_id")]
    TermInvalidId,
    #[serde(rename = "rest_theme_not_found")]
    ThemeNotFound,
    #[serde(rename = "rest_type_invalid")]
    TypeInvalid,
    #[serde(rename = "rest_not_logged_in")]
    Unauthorized,
    #[serde(rename = "rest_upload_no_data")]
    UploadNoData,
    #[serde(rename = "rest_user_cannot_delete")]
    UserCannotDelete,
    #[serde(rename = "rest_user_cannot_view")]
    UserCannotView,
    #[serde(rename = "rest_user_invalid_email")]
    UserInvalidEmail,
    #[serde(rename = "rest_user_invalid_id")]
    UserInvalidId,
    #[serde(rename = "rest_user_invalid_reassign")]
    UserInvalidReassign,
    #[serde(rename = "rest_user_invalid_role")]
    UserInvalidRole,
    #[serde(rename = "rest_user_invalid_slug")]
    UserInvalidSlug,
    #[serde(rename = "rest_widget_not_found")]
    WidgetNotFound,
    #[serde(rename = "rest_widget_type_invalid")]
    WidgetTypeInvalid,
    // ------------------------------------------------------------------------------------
    // Untested, because we are unable to create the necessary conditions for them
    // ------------------------------------------------------------------------------------
    /// The caller may not run this ability: it lacks the capability the
    /// ability requires, `manage_options` in the case of
    /// `core/get-site-info`. The status is 401 when the request carried no
    /// credentials and 403 when it did.
    #[serde(rename = "rest_ability_cannot_execute")]
    AbilityCannotExecute,
    /// The input doesn't match the ability's input schema, such as a `fields`
    /// entry the site's ability doesn't define. Note that core raises this one
    /// without the `rest_` prefix.
    #[serde(rename = "ability_invalid_input")]
    AbilityInvalidInput,
    /// The HTTP method doesn't match the ability's annotations: a `readonly`
    /// ability takes a GET, an ability that is both `destructive` and
    /// `idempotent` a DELETE, and any other a POST.
    #[serde(rename = "rest_ability_invalid_method")]
    AbilityInvalidMethod,
    /// No such ability is registered, or it isn't exposed over REST. A plugin
    /// can unregister a core ability, and the standalone Abilities API feature
    /// plugin registers the namespace on an older core with no core abilities
    /// behind it.
    #[serde(rename = "rest_ability_not_found")]
    AbilityNotFound,
    #[serde(rename = "application_passwords_disabled")]
    ApplicationPasswordsDisabled,
    #[serde(rename = "application_passwords_disabled_for_user")]
    ApplicationPasswordsDisabledForUser,
    #[serde(rename = "rest_cannot_assign_sticky")]
    CannotAssignSticky,
    #[serde(rename = "rest_cannot_assign_term")]
    CannotAssignTerm,
    #[serde(rename = "rest_cannot_edit_file_type")]
    CannotEditFileType,
    #[serde(rename = "rest_cannot_edit_image")]
    CannotEditImage,
    #[serde(rename = "rest_cannot_edit_others")]
    CannotEditOthers,
    #[serde(rename = "rest_cannot_manage_application_passwords")]
    CannotManageApplicationPasswords,
    #[serde(rename = "rest_cannot_publish")]
    CannotPublish,
    #[serde(rename = "rest_cannot_read_type")]
    CannotReadType,
    #[serde(rename = "comment_duplicate")]
    CommentDuplicate,
    #[serde(rename = "rest_comment_failed_create")]
    CommentFailedCreate,
    #[serde(rename = "rest_comment_failed_edit")]
    CommentFailedEdit,
    #[serde(rename = "comment_flood")]
    CommentFlood,
    #[serde(rename = "rest_comment_login_required")]
    CommentLoginRequired,
    #[serde(rename = "rest_forbidden_status")]
    ForbiddenStatus,
    #[serde(rename = "rest_image_not_edited")]
    ImageNotEdited,
    #[serde(rename = "rest_image_crop_failed")]
    ImageCropFailed,
    #[serde(rename = "rest_image_rotation_failed")]
    ImageRotationFailed,
    #[serde(rename = "rest_invalid_featured_media")]
    InvalidFeaturedMedia,
    #[serde(rename = "rest_no_authenticated_app_password")]
    NoAuthenticatedAppPassword,
    #[serde(rename = "rest_no_featured_media")]
    NoFeaturedMedia,
    #[serde(rename = "rest_search_handler_error")]
    SearchHandlerError,
    #[serde(rename = "rest_search_invalid_page_number")]
    SearchInvalidPageNumber,
    #[serde(rename = "rest_search_invalid_type")]
    SearchInvalidType,
    #[serde(rename = "rest_template_insert_error")]
    TemplateInsertError,
    #[serde(rename = "rest_upload_file_error")]
    UploadFileError,
    #[serde(rename = "rest_upload_file_too_big")]
    UploadFileTooBig,
    #[serde(rename = "rest_upload_hash_mismatch")]
    UploadHashMismatch,
    #[serde(rename = "rest_upload_invalid_disposition")]
    UploadInvalidDisposition,
    #[serde(rename = "rest_upload_limited_space")]
    UploadLimitedSpace,
    #[serde(rename = "rest_upload_no_content_disposition")]
    UploadNoContentDisposition,
    #[serde(rename = "rest_upload_no_content_type")]
    UploadNoContentType,
    #[serde(rename = "rest_upload_sideload_error")]
    UploadSideloadError,
    #[serde(rename = "rest_upload_user_quota_exceeded")]
    UploadUserQuotaExceeded,
    #[serde(rename = "rest_url_required")]
    UrlRequired,
    #[serde(rename = "rest_user_cannot_delete_post")]
    UserCannotDeletePost, // See `rest_cannot_delete` instead
    #[serde(rename = "rest_unknown_attachment")]
    UnknownAttachment,
    #[serde(rename = "rest_unknown_image_file_type")]
    UnknownImageFileType,
    // ------------------------------------------------------------------------------------
    // Untested, because we believe these errors require multisite
    // ------------------------------------------------------------------------------------
    #[serde(rename = "rest_cannot_manage_network_plugins")]
    CannotManageNetworkPlugins,
    #[serde(rename = "rest_network_only_plugin")]
    NetworkOnlyPlugin,
    #[serde(rename = "rest_user_create")]
    UserCreate,
    // ------------------------------------------------------------------------------------
    // Untested, because we don't think these errors are possible to get while using this library
    // ------------------------------------------------------------------------------------
    /// If a plugin is tried to be activated without the `activate_plugin` permission.
    /// However, in a default setup a prior check of `activate_plugins` will fail
    /// resulting in `CannotManagePlugins` error instead.
    #[serde(rename = "rest_cannot_activate_plugin")]
    CannotActivatePlugin,
    // If the create comment request includes an id.
    #[serde(rename = "rest_comment_exists")]
    CommentExists,
    /// If a plugin is tried to be deactivated without the `deactivate_plugin` permission.
    /// However, in a default setup a prior check of `deactivate_plugin` will fail
    /// resulting in `CannotManagePlugins` error instead.
    #[serde(rename = "rest_cannot_deactivate_plugin")]
    CannotDeactivatePlugin,
    // If a `comment_type` parameter is passed while creating / editing a comment.
    #[serde(rename = "rest_invalid_comment_type")]
    InvalidCommentType,
    // If a menu item URL fails sanitize_url() validation (e.g., javascript: protocol).
    // Defined in schema validation callback (https://github.com/WordPress/WordPress/blob/6.8/wp-includes/rest-api/endpoints/class-wp-rest-menu-items-controller.php#L881-L884),
    // but WordPress wraps validation errors in `rest_invalid_param` before returning them.
    // See: https://github.com/WordPress/WordPress/blob/6.8/wp-includes/rest-api/class-wp-rest-request.php#L936-L953
    #[serde(rename = "rest_invalid_url")]
    InvalidUrl,
    // If the create post request includes an id.
    #[serde(rename = "rest_post_exists")]
    PostExists,
    /// If a revision doesn't belong to the specified parent post.
    /// However, WordPress validates revision existence first via `get_revision()` which will
    /// return `rest_post_invalid_id` before checking parent-child relationships.
    #[serde(rename = "rest_revision_parent_id_mismatch")]
    RevisionParentIdMismatch,
    // If a create/update request to a non-hierarchical endpoint, such as `/tags`, include
    // `parent` argument
    #[serde(rename = "rest_taxonomy_not_hierarchical")]
    TaxonomyNotHierarchical,
    // If the template is already trashed, the server returns `rest_template_not_found`
    #[serde(rename = "rest_template_already_trashed")]
    TemplateAlreadyTrashed,
    // If `force=true` is missing from delete user request.
    // If trash is not supported for the post type: https://github.com/WordPress/WordPress/blob/6.6.2/wp-includes/rest-api/endpoints/class-wp-rest-posts-controller.php#L1011-L1029
    #[serde(rename = "rest_trash_not_supported")]
    TrashNotSupported,
    // If the create user request includes an id.
    #[serde(rename = "rest_user_exists")]
    UserExists,
    // If username is included in the update user request.
    #[serde(rename = "rest_user_invalid_argument")]
    UserInvalidArgument,
    #[serde(rename = "rest_user_invalid_username")]
    UserInvalidUsername,
    #[serde(rename = "rest_user_invalid_password")]
    UserInvalidPassword,
    // ------------------------------------------------------------------------------------
    // All WpCore internal errors _should_ be wrapped as a `WpRestErrorCode` by the server.
    // However, in some cases they are sent back directly.
    // ------------------------------------------------------------------------------------
    #[serde(rename = "could_not_remove_plugin")]
    WpCoreCouldNotRemovePlugin,
    #[serde(rename = "could_not_resume_plugin")]
    WpCoreCouldNotResumePlugin,
    #[serde(rename = "folder_exists")]
    WpCoreFolderExists,
    #[serde(rename = "fs_error")]
    WpCoreFsError,
    #[serde(rename = "fs_no_plugins_dir")]
    WpCoreFsNoPluginsDir,
    #[serde(rename = "fs_unavailable")]
    WpCoreFsUnavailable,
    #[serde(rename = "no_plugin_header")]
    WpCoreNoPluginHeader,
    #[serde(rename = "plugin_invalid")]
    WpCorePluginInvalid,
    #[serde(rename = "plugin_missing_dependencies")]
    WpCorePluginMissingDependencies,
    #[serde(rename = "plugin_not_found")]
    WpCorePluginNotFound,
    #[serde(rename = "plugin_php_incompatible")]
    WpCorePluginPhpIncompatible,
    #[serde(rename = "plugin_wp_incompatible")]
    WpCorePluginWpIncompatible,
    #[serde(rename = "plugin_wp_php_incompatible")]
    WpCorePluginWpPhpIncompatible,
    #[serde(rename = "plugins_invalid")]
    WpCorePluginsInvalid,
    #[serde(rename = "plugins_api_failed")]
    WpCorePluginsApiFailed,
    #[serde(rename = "unable_to_connect_to_filesystem")]
    WpCoreUnableToConnectToFilesystem,
    #[serde(rename = "unable_to_determine_installed_plugin")]
    WpCoreUnableToDetermineInstalledPlugin,
    #[serde(rename = "unexpected_output")]
    WpCoreUnexpectedOutput,
    // ------------------------------------------------------------------------------------
    // Bearer token errors, as returned by WordPress.com
    // ------------------------------------------------------------------------------------
    /// The bearer token is invalid. Returned by the `/wp/v2` proxy and `/wpcom/v2`.
    #[serde(rename = "oauth2_invalid_token")]
    OAuth2InvalidToken,
    /// The bearer token is invalid. Returned by `/rest/v1.x`.
    #[serde(rename = "invalid_token")]
    InvalidToken,
    /// The bearer token is valid but too old for the endpoint, such as account security
    /// settings. Signing in again issues a fresh token.
    #[serde(rename = "reauthorization_required")]
    ReauthorizationRequired,
    // ------------------------------------------------------------------------------------
    // Fallback to a `String` error code
    // ------------------------------------------------------------------------------------
    #[serde(untagged)]
    CustomError(String),
}

impl WpErrorCode {
    fn is_unauthorized(&self) -> bool {
        matches!(
            self,
            Self::Unauthorized
                | Self::OAuth2InvalidToken
                | Self::InvalidToken
                | Self::ReauthorizationRequired
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error, WpDeriveLocalizable)]
pub enum RequestExecutionError {
    RequestExecutionFailed {
        status_code: Option<u32>,
        redirects: Option<Vec<WpRedirect>>,
        reason: RequestExecutionErrorReason,
        request_url: String,
        request_method: RequestMethod,
    },
    MediaFileNotFound {
        file_path: String,
    },
    /// A media file that exists but could not be read while its multipart body was
    /// being serialized (e.g. deleted mid-upload, or a storage read error).
    ///
    /// Distinct from [`RequestExecutionError::MediaFileNotFound`], raised when the
    /// file can't be opened at all: here it opened and then failed partway through.
    MediaFileUnreadable {
        file_path: String,
    },
}

impl WpSupportsLocalization for RequestExecutionError {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            RequestExecutionError::RequestExecutionFailed { reason, .. } => reason.message_bundle(),
            RequestExecutionError::MediaFileNotFound { file_path } => {
                WpMessages::media_file_not_found(file_path)
            }
            RequestExecutionError::MediaFileUnreadable { file_path } => {
                WpMessages::media_file_unreadable(file_path)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum)]
pub enum InvalidSslErrorReason {
    CertificateNotValidForName {
        hostname: String,
        presented_hostnames: Vec<String>,
    },
    GenericSslError,
}

impl InvalidSslErrorReason {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            Self::CertificateNotValidForName { .. } => {
                WpMessages::invalid_ssl_error_certificate_not_valid_for_name()
            }
            Self::GenericSslError => WpMessages::invalid_ssl_error_generic_ssl_error(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Enum, WpDeriveLocalizable)]
pub enum RequestExecutionErrorReason {
    // A case where there's an SSL certificate present, but it's untrusted (maybe it's self-signed, expired, or for the wrong domain)
    InvalidSslError {
        reason: InvalidSslErrorReason,
    },
    NonExistentSiteError {
        error_message: Option<String>,
        suggested_action: Option<String>,
    },
    HttpAuthenticationRequiredError {
        hostname: String,
        method: Option<HttpAuthMethod>,
    },
    HttpAuthenticationRejectedError {
        hostname: String,
        method: Option<HttpAuthMethod>,
    },
    HttpForbiddenError {
        hostname: String,
    },
    HttpTimeoutError,
    MisconfiguredHttpAuthenticationError {
        issue: HttpAuthMethodParsingError,
    },
    MisconfiguredRateLimitError,
    DeviceIsOfflineError {
        error_message: String,
    },
    CancellationError,
    // The host resolved, but the connection failed: it could not be
    // established (refused, no route, or the host was unreachable), or, on
    // Kotlin, it broke after it opened. On Kotlin, then, the request may
    // already have reached the server.
    ConnectionError {
        reason: String,
    },
    HttpError {
        reason: String,
    },
    GenericError {
        error_message: String,
    },
    /// Cloudflare, in front of the site, answered with its own error instead of
    /// passing the request to the site's server. Usually only the site owner or
    /// host can fix it.
    ///
    /// Responses the site's own server wrote are never classified this way,
    /// even though they pass through Cloudflare too.
    CloudflareError {
        status_code: u32,
        /// Cloudflare's own code (`522`, `1020`, …), when the response says.
        /// Its nginx-style 413 and 502 pages, block pages and challenges don't.
        cloudflare_code: Option<u32>,
        kind: CloudflareErrorKind,
        /// Identifies the request in Cloudflare's logs, for support requests.
        ray_id: Option<String>,
        /// Seconds Cloudflare asks the client to wait before retrying.
        retry_after: Option<u64>,
    },
}

impl RequestExecutionErrorReason {
    /// Whether the site couldn't be reached: its host did not resolve
    /// (`NonExistentSiteError`), or the connection to it failed
    /// (`ConnectionError`).
    ///
    /// For a DNS failure, or a connection that couldn't be established (refused,
    /// no route, or the host was unreachable), this is portable: every executor
    /// (Swift, Kotlin, and `reqwest`) classifies both the same way. To tell the
    /// two apart — a domain that doesn't resolve vs. a server that's down —
    /// match `NonExistentSiteError` and `ConnectionError` directly.
    ///
    /// A connection that breaks after it opened, such as a reset mid-upload,
    /// differs by platform. Kotlin reports it as `ConnectionError`, so this is
    /// `true` for it, and the request may already have reached the server.
    /// `reqwest` reports it as `HttpError` or `GenericError`, and Swift reports a
    /// lost connection (`networkConnectionLost`) as `DeviceIsOfflineError`.
    ///
    /// Distinct from [`RequestExecutionErrorReason::is_device_offline`]: this
    /// indicates a problem reaching *this particular site*, not a loss of device
    /// connectivity.
    ///
    /// A connect *timeout* is **not** included: neither the `reqwest` nor the
    /// Kotlin executor can reliably separate a connect timeout from a read
    /// timeout, so those remain `HttpTimeoutError`. See #1495.
    ///
    /// A site URL rejected while parsing never reaches this predicate: it
    /// surfaces as [`WpApiError::SiteUrlParsingError`], which carries no
    /// `RequestExecutionErrorReason`. On Swift a URL that only `URLSession`
    /// rejects at request time (`badURL`) is classified as `NonExistentSiteError`
    /// — the executor has no dedicated invalid-URL reason, so it's the nearest
    /// fit. That branch appears unreachable in practice (request URLs are
    /// normalized before they reach the platform, which repairs the rest); it is
    /// covered for completeness.
    pub fn is_site_unreachable(&self) -> bool {
        matches!(
            self,
            Self::NonExistentSiteError { .. } | Self::ConnectionError { .. }
        )
    }

    /// Whether the request failed because the device has no network connection.
    ///
    /// Distinct from [`RequestExecutionErrorReason::is_site_unreachable`]: the
    /// site itself may be perfectly healthy.
    ///
    /// # Platform differences
    ///
    /// Offline detection depends on a platform signal, so it is not uniform.
    /// Swift derives it from the OS-reported `URLError` codes: the device has no
    /// connection (`notConnectedToInternet`, `networkConnectionLost`) or is barred
    /// from using one right now (`dataNotAllowed`, `internationalRoamingOff`,
    /// `callIsActive`). Kotlin consults a caller-supplied
    /// `NetworkAvailabilityProvider` when a DNS lookup fails, and before it
    /// reports a `ConnectionError`. The `reqwest` executor has neither and never
    /// constructs `DeviceIsOfflineError`, so this always returns `false` there —
    /// an offline request typically surfaces as a DNS failure
    /// (`NonExistentSiteError`) or a connect error (`ConnectionError`) instead.
    pub fn is_device_offline(&self) -> bool {
        matches!(self, Self::DeviceIsOfflineError { .. })
    }

    /// The host (with its port, when the URL names one) of the request that
    /// failed, for the `hostname` these reasons carry.
    ///
    /// The full request URL would leak whatever its query string holds — a
    /// protected post's password, a WordPress.com access token — into both the
    /// localized message these reasons produce and any log line that prints
    /// them. Yields an empty string for a URL with no host.
    pub(crate) fn hostname_of(request_url: &str) -> String {
        let Ok(url) = url::Url::parse(request_url) else {
            return String::new();
        };
        let Some(host) = url.host_str() else {
            return String::new();
        };
        match url.port() {
            Some(port) => format!("{host}:{port}"),
            None => host.to_string(),
        }
    }

    pub fn try_from_response(response: &WpNetworkResponse) -> Option<Self> {
        if response.status_code < 400 {
            return None;
        }

        // TODO: We are currently parsing the response for `WpError` twice. There is currently no
        // good way to avoid it, but we are planning to rework some of the error handling once we
        // finish the login work. At that time, we'll try to remove the double parsing.
        if WpError::try_parse(&response.body).is_some() {
            // A `WpError` is the site's own response, so it's neither an auth error nor
            // Cloudflare's, whatever headers it came with.
            return None;
        }

        // Before the 401/403 handling, so a Cloudflare 1020 (a 403) isn't reported as the
        // site's server denying access.
        if let Some(cloudflare) = CloudflareErrorResponse::try_from_response(response) {
            return Some(Self::CloudflareError {
                status_code: response.status_code,
                cloudflare_code: cloudflare.cloudflare_code,
                kind: cloudflare.kind,
                ray_id: cloudflare.ray_id,
                retry_after: cloudflare.retry_after,
            });
        }

        if response.status_code != 401 && response.status_code != 403 {
            return None;
        }

        let reason = match response.get_http_auth_method() {
            Ok(maybe_method) => match maybe_method {
                Some(method) => {
                    if response.request_header_map.has_http_authentication() {
                        RequestExecutionErrorReason::HttpAuthenticationRejectedError {
                            hostname: Self::hostname_of(&response.request_url.0),
                            method: Some(method),
                        }
                    } else {
                        RequestExecutionErrorReason::HttpAuthenticationRequiredError {
                            hostname: Self::hostname_of(&response.request_url.0),
                            method: Some(method),
                        }
                    }
                }
                None => {
                    if response.request_header_map.has_http_authentication() {
                        RequestExecutionErrorReason::HttpAuthenticationRejectedError {
                            hostname: Self::hostname_of(&response.request_url.0),
                            method: None,
                        }
                    } else {
                        RequestExecutionErrorReason::HttpForbiddenError {
                            hostname: Self::hostname_of(&response.request_url.0),
                        }
                    }
                }
            },
            Err(e) => {
                RequestExecutionErrorReason::MisconfiguredHttpAuthenticationError { issue: e }
            }
        };
        Some(reason)
    }
}

/// Whether the site could not be reached at all — the host did not resolve, or
/// the host resolved but no connection could be established.
///
/// See [`RequestExecutionErrorReason::is_site_unreachable`] for what does and
/// does not count, and match `NonExistentSiteError` / `ConnectionError` directly
/// to tell a DNS failure apart from a failed connection.
#[uniffi::export]
pub fn request_execution_error_reason_is_site_unreachable(
    reason: &RequestExecutionErrorReason,
) -> bool {
    reason.is_site_unreachable()
}

/// Whether the request failed because the device has no network connection.
#[uniffi::export]
pub fn request_execution_error_reason_is_device_offline(
    reason: &RequestExecutionErrorReason,
) -> bool {
    reason.is_device_offline()
}

impl WpSupportsLocalization for RequestExecutionErrorReason {
    fn message_bundle(&self) -> MessageBundle<'_> {
        match self {
            RequestExecutionErrorReason::InvalidSslError { reason } => reason.message_bundle(),
            RequestExecutionErrorReason::NonExistentSiteError { .. } => {
                WpMessages::non_existent_site_error()
            }
            RequestExecutionErrorReason::HttpAuthenticationRequiredError { hostname, .. } => {
                WpMessages::http_authentication_required_error(hostname)
            }
            RequestExecutionErrorReason::HttpAuthenticationRejectedError { hostname, .. } => {
                WpMessages::http_authentication_rejected_error(hostname)
            }
            RequestExecutionErrorReason::MisconfiguredHttpAuthenticationError { .. } => {
                WpMessages::misconfigured_http_authentication_error()
            }
            RequestExecutionErrorReason::MisconfiguredRateLimitError => {
                WpMessages::misconfigured_rate_limit_error()
            }
            RequestExecutionErrorReason::HttpForbiddenError { hostname } => {
                WpMessages::http_forbidden_error(hostname)
            }
            RequestExecutionErrorReason::DeviceIsOfflineError { error_message } => {
                // A platform executor may hand us its own already-localized offline
                // string (e.g. Apple's `URLError.localizedDescription`); pass that
                // through. When it supplies none (empty), render our own translated
                // message rather than echoing a raw diagnostic like a DNS failure.
                if error_message.is_empty() {
                    WpMessages::device_is_offline()
                } else {
                    WpMessages::just(error_message)
                }
            }
            RequestExecutionErrorReason::ConnectionError { reason } => {
                WpMessages::connection_error(reason)
            }
            RequestExecutionErrorReason::HttpError { reason } => {
                WpMessages::http_server_error(reason)
            }
            RequestExecutionErrorReason::GenericError { error_message } => {
                WpMessages::just(error_message)
            }
            RequestExecutionErrorReason::HttpTimeoutError => WpMessages::http_timeout_error(),
            RequestExecutionErrorReason::CancellationError => WpMessages::http_cancellation_error(),
            RequestExecutionErrorReason::CloudflareError {
                status_code,
                cloudflare_code,
                kind,
                ..
            } => match kind {
                CloudflareErrorKind::RequestTooLarge => {
                    WpMessages::cloudflare_error_request_too_large()
                }
                CloudflareErrorKind::OriginError => WpMessages::cloudflare_error_origin_error(),
                CloudflareErrorKind::OriginDown => WpMessages::cloudflare_error_origin_down(),
                CloudflareErrorKind::OriginTimeout => WpMessages::cloudflare_error_origin_timeout(),
                CloudflareErrorKind::OriginUnreachable => {
                    WpMessages::cloudflare_error_origin_unreachable()
                }
                CloudflareErrorKind::OriginSsl => WpMessages::cloudflare_error_origin_ssl(),
                CloudflareErrorKind::CloudflareInternal => {
                    WpMessages::cloudflare_error_cloudflare_internal()
                }
                CloudflareErrorKind::RateLimited => WpMessages::cloudflare_error_rate_limited(),
                CloudflareErrorKind::AccessDenied => WpMessages::cloudflare_error_access_denied(),
                CloudflareErrorKind::Challenge => WpMessages::cloudflare_error_challenge(),
                // A string, so the code isn't formatted as a number ("1,020").
                CloudflareErrorKind::Other => WpMessages::cloudflare_error_other(
                    cloudflare_code.unwrap_or(*status_code).to_string(),
                ),
            },
        }
    }
}

impl From<RequestExecutionError> for WpApiError {
    fn from(value: RequestExecutionError) -> Self {
        match value {
            RequestExecutionError::RequestExecutionFailed {
                status_code,
                redirects,
                reason,
                request_url,
                request_method,
            } => Self::RequestExecutionFailed {
                status_code,
                redirects,
                reason,
                request_url,
                request_method,
            },
            RequestExecutionError::MediaFileNotFound { file_path } => {
                Self::MediaFileNotFound { file_path }
            }
            RequestExecutionError::MediaFileUnreadable { file_path } => {
                Self::MediaFileUnreadable { file_path }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rstest::rstest;

    fn non_existent_site() -> RequestExecutionErrorReason {
        RequestExecutionErrorReason::NonExistentSiteError {
            error_message: None,
            suggested_action: None,
        }
    }

    fn device_is_offline() -> RequestExecutionErrorReason {
        RequestExecutionErrorReason::DeviceIsOfflineError {
            error_message: "offline".to_string(),
        }
    }

    fn connection_error() -> RequestExecutionErrorReason {
        RequestExecutionErrorReason::ConnectionError {
            reason: "connection refused".to_string(),
        }
    }

    /// The WordPress REST API names the error code field `code`.
    #[test]
    fn test_parses_wp_rest_api_error_body() {
        let body =
            br#"{"code":"rest_cannot_view","message":"Sorry, you are not allowed to do that."}"#;
        let parsed = WpError::try_parse(body).expect("body should parse as an error");

        assert_eq!(parsed.code, WpErrorCode::CannotView);
        assert_eq!(parsed.message, "Sorry, you are not allowed to do that.");
    }

    /// WordPress.com REST v1.x names it `error` instead. Both shapes have to
    /// reach callers as `WpApiError::WpError`, or a v1.x rejection arrives as
    /// an opaque `UnknownError` with no code to branch on.
    #[test]
    fn test_parses_wp_com_rest_v1_error_body() {
        let body = br#"{"error":"invalid_query","message":"Domain searches must contain a word"}"#;
        let parsed = WpError::try_parse(body).expect("body should parse as an error");

        assert_eq!(
            parsed.code,
            WpErrorCode::CustomError("invalid_query".to_string())
        );
        assert_eq!(parsed.message, "Domain searches must contain a word");
    }

    /// Bodies recorded from WordPress.com.
    #[rstest]
    #[case::wp_v2_proxy(
        br#"{"code":"oauth2_invalid_token","message":"The OAuth2 token is invalid.","data":{"status":401}}"#,
        WpErrorCode::OAuth2InvalidToken
    )]
    #[case::rest_v1(
        br#"{"error":"invalid_token","message":"The OAuth2 token is invalid."}"#,
        WpErrorCode::InvalidToken
    )]
    #[case::rest_v1_fresh_token_required(
        br#"{"error":"reauthorization_required","message":"A fresh access token must be used to query information about the current user."}"#,
        WpErrorCode::ReauthorizationRequired
    )]
    fn test_parses_wp_com_token_errors_as_unauthorized(
        #[case] body: &[u8],
        #[case] expected: WpErrorCode,
    ) {
        let parsed = WpError::try_parse(body).expect("body should parse as an error");

        assert_eq!(parsed.code, expected);
        assert!(parsed.code.is_unauthorized());
    }

    /// OAuth2 rejections carry `error` without a `message`, so they stay
    /// outside this shape and fall through to the other error paths.
    #[test]
    fn test_does_not_parse_oauth2_error_body() {
        let body = br#"{"error":"invalid_token","error_description":"The token is invalid"}"#;

        assert_eq!(WpError::try_parse(body), None);
    }

    /// The `hostname` these reasons carry names the site, and nothing else. It
    /// reaches both a user-facing localized message and any log line that
    /// prints the reason, so a query string must not survive in it.
    #[rstest]
    #[case::plain("https://example.com/wp-json/wp/v2/users/me", "example.com")]
    #[case::drops_the_query(
        "https://example.com/wp-json/wp/v2/posts/7?password=hunter2",
        "example.com"
    )]
    #[case::drops_authority_credentials("https://admin:hunter2@example.com/wp-json", "example.com")]
    #[case::keeps_a_non_default_port("http://localhost:8888/wp-json", "localhost:8888")]
    #[case::drops_the_fragment("https://example.com/callback#access_token=abc", "example.com")]
    #[case::unparsable_url_yields_nothing("wp-json/wp/v2/users", "")]
    fn hostname_of_names_the_site_only(#[case] request_url: &str, #[case] expected: &str) {
        assert_eq!(
            RequestExecutionErrorReason::hostname_of(request_url),
            expected
        );
    }

    #[test]
    fn test_is_site_unreachable_matches_dns_and_connection_failures() {
        // The site is unreachable whether its host didn't resolve (DNS) or the
        // host resolved but the connection couldn't be established.
        assert!(non_existent_site().is_site_unreachable());
        assert!(connection_error().is_site_unreachable());

        // Neither is the device being offline.
        assert!(!non_existent_site().is_device_offline());
        assert!(!connection_error().is_device_offline());
    }

    #[test]
    fn test_is_device_offline_matches_device_is_offline_error() {
        let reason = device_is_offline();
        assert!(reason.is_device_offline());
        assert!(!reason.is_site_unreachable());
    }

    /// An offline device supplies no platform message, so the library renders its own
    /// localized, translated string rather than echoing a raw DNS diagnostic. This is the
    /// empty-`error_message` path the Kotlin executor now takes.
    #[test]
    fn device_offline_without_platform_message_renders_localized_fallback() {
        use wp_localization::{WpLocale, WpLocalizable};
        let offline = RequestExecutionErrorReason::DeviceIsOfflineError {
            error_message: String::new(),
        };
        assert_eq!(
            offline.localize(Some(WpLocale::from("en-US"))),
            "No internet connection. Please check your network settings and try again."
        );
    }

    /// When a platform executor supplies its own already-localized offline description (as the
    /// Swift executor does with Apple's `URLError`), it is preserved rather than replaced.
    #[test]
    fn device_offline_with_platform_message_passes_it_through() {
        use wp_localization::{WpLocale, WpLocalizable};
        let offline = RequestExecutionErrorReason::DeviceIsOfflineError {
            error_message: "The Internet connection appears to be offline.".to_string(),
        };
        assert_eq!(
            offline.localize(Some(WpLocale::from("en-US"))),
            "The Internet connection appears to be offline."
        );
    }

    /// Neither predicate should fire for the other reasons, which represent a
    /// site that *was* reached but responded unusably, or a failure unrelated to
    /// connectivity.
    #[rstest]
    #[case::http_timeout(RequestExecutionErrorReason::HttpTimeoutError)]
    #[case::cancellation(RequestExecutionErrorReason::CancellationError)]
    #[case::misconfigured_rate_limit(RequestExecutionErrorReason::MisconfiguredRateLimitError)]
    #[case::invalid_ssl(RequestExecutionErrorReason::InvalidSslError {
        reason: InvalidSslErrorReason::GenericSslError,
    })]
    #[case::http_forbidden(RequestExecutionErrorReason::HttpForbiddenError {
        hostname: "example.com".to_string(),
    })]
    #[case::http_authentication_required(
        RequestExecutionErrorReason::HttpAuthenticationRequiredError {
            hostname: "example.com".to_string(),
            method: None,
        }
    )]
    #[case::http_authentication_rejected(
        RequestExecutionErrorReason::HttpAuthenticationRejectedError {
            hostname: "example.com".to_string(),
            method: None,
        }
    )]
    #[case::misconfigured_http_authentication(
        RequestExecutionErrorReason::MisconfiguredHttpAuthenticationError {
            issue: HttpAuthMethodParsingError::Unknown,
        }
    )]
    #[case::http_error(RequestExecutionErrorReason::HttpError {
        reason: "connection failed".to_string(),
    })]
    #[case::generic(RequestExecutionErrorReason::GenericError {
        error_message: "boom".to_string(),
    })]
    #[case::cloudflare(cloudflare_error(CloudflareErrorKind::OriginDown))]
    fn test_neither_predicate_matches_other_reasons(#[case] reason: RequestExecutionErrorReason) {
        assert!(!reason.is_site_unreachable());
        assert!(!reason.is_device_offline());
    }

    fn cloudflare_error(kind: CloudflareErrorKind) -> RequestExecutionErrorReason {
        RequestExecutionErrorReason::CloudflareError {
            status_code: 530,
            cloudflare_code: Some(1016),
            kind,
            ray_id: None,
            retry_after: None,
        }
    }

    #[rstest]
    #[case::request_too_large(
        CloudflareErrorKind::RequestTooLarge,
        "This file is larger than your site's Cloudflare settings allow."
    )]
    #[case::origin_error(
        CloudflareErrorKind::OriginError,
        "Cloudflare couldn't get a valid response from your site's server."
    )]
    #[case::origin_down(
        CloudflareErrorKind::OriginDown,
        "Cloudflare reports that your site's server is down."
    )]
    #[case::origin_timeout(
        CloudflareErrorKind::OriginTimeout,
        "Cloudflare reports that your site's server isn't responding."
    )]
    #[case::origin_unreachable(
        CloudflareErrorKind::OriginUnreachable,
        "Cloudflare can't reach your site's server."
    )]
    #[case::origin_ssl(
        CloudflareErrorKind::OriginSsl,
        "Your site's server has an SSL problem, according to Cloudflare."
    )]
    #[case::cloudflare_internal(
        CloudflareErrorKind::CloudflareInternal,
        "Cloudflare had a problem handling this request. Try again shortly."
    )]
    #[case::rate_limited(
        CloudflareErrorKind::RateLimited,
        "Cloudflare is limiting requests to your site. Try again shortly."
    )]
    #[case::access_denied(
        CloudflareErrorKind::AccessDenied,
        "A Cloudflare security rule on your site blocked this request."
    )]
    #[case::challenge(
        CloudflareErrorKind::Challenge,
        "Your site's Cloudflare bot protection is blocking the app."
    )]
    #[case::other(
        CloudflareErrorKind::Other,
        // Fluent wraps placeables in bidi isolation marks.
        "Cloudflare returned an error (code \u{2068}1016\u{2069})."
    )]
    fn every_cloudflare_error_kind_has_an_en_us_message(
        #[case] kind: CloudflareErrorKind,
        #[case] expected: &str,
    ) {
        use wp_localization::{WpLocale, WpLocalizable};
        assert_eq!(
            cloudflare_error(kind).localize(Some(WpLocale::from("en-US"))),
            expected
        );
    }

    /// Without a Cloudflare code, the message names the HTTP status instead.
    #[test]
    fn other_cloudflare_error_without_a_code_names_the_http_status() {
        use wp_localization::{WpLocale, WpLocalizable};
        let reason = RequestExecutionErrorReason::CloudflareError {
            status_code: 400,
            cloudflare_code: None,
            kind: CloudflareErrorKind::Other,
            ray_id: None,
            retry_after: None,
        };
        assert_eq!(
            reason.localize(Some(WpLocale::from("en-US"))),
            "Cloudflare returned an error (code \u{2068}400\u{2069})."
        );
    }

    mod try_parse_recorded_responses {
        use super::*;
        use crate::cloudflare::tests::recorded_response;

        fn try_parse(file_name: &str) -> WpApiError {
            WpApiError::try_parse(&recorded_response(
                file_name,
                "https://example.com/wp-json/wp/v2/users/me?password=hunter2",
            ))
            .expect("An error response parses as an error")
        }

        #[rstest]
        #[case::too_large("cf-413-html.http", 413, CloudflareErrorKind::RequestTooLarge)]
        #[case::bad_gateway("cf-502-html.http", 502, CloudflareErrorKind::OriginError)]
        #[case::firewall_rule("cf-1020-plain-text.http", 403, CloudflareErrorKind::AccessDenied)]
        #[case::origin_timeout("cf-522-json.http", 522, CloudflareErrorKind::OriginTimeout)]
        #[case::challenge("cf-challenge.http", 403, CloudflareErrorKind::Challenge)]
        fn cloudflare_errors(
            #[case] file_name: &str,
            #[case] status: u32,
            #[case] expected_kind: CloudflareErrorKind,
        ) {
            let error = try_parse(file_name);
            assert_eq!(error.status_code(), Some(status));
            let WpApiError::RequestExecutionFailed {
                reason:
                    RequestExecutionErrorReason::CloudflareError {
                        status_code, kind, ..
                    },
                ..
            } = error
            else {
                panic!("Expected a Cloudflare error, got {error:#?}");
            };
            assert_eq!(status_code, status);
            assert_eq!(kind, expected_kind);
        }

        #[test]
        fn cloudflare_json_error_reads_retry_after() {
            let WpApiError::RequestExecutionFailed {
                reason:
                    RequestExecutionErrorReason::CloudflareError {
                        cloudflare_code,
                        retry_after,
                        ray_id,
                        ..
                    },
                ..
            } = try_parse("cf-522-json.http")
            else {
                panic!("Expected a Cloudflare error");
            };
            assert_eq!(cloudflare_code, Some(522));
            assert_eq!(retry_after, Some(120));
            assert!(ray_id.is_some());
        }

        #[test]
        fn wordpress_error_behind_cloudflare() {
            assert!(matches!(
                try_parse("origin-wp-error-behind-cloudflare.http"),
                WpApiError::WpError {
                    error_code: WpErrorCode::Unauthorized,
                    status_code: 401,
                    ..
                }
            ));
        }

        #[test]
        fn origin_502_behind_cloudflare() {
            assert!(matches!(
                try_parse("origin-apache-502-behind-cloudflare.http"),
                WpApiError::UnknownError {
                    status_code: 502,
                    ..
                }
            ));
        }

        #[test]
        fn origin_413_without_cloudflare() {
            assert!(matches!(
                try_parse("origin-nginx-413.http"),
                WpApiError::UnknownError {
                    status_code: 413,
                    ..
                }
            ));
        }

        #[test]
        fn http_authentication_behind_cloudflare() {
            assert!(matches!(
                try_parse("origin-basic-auth-401-behind-cloudflare.http"),
                WpApiError::RequestExecutionFailed {
                    reason: RequestExecutionErrorReason::HttpAuthenticationRequiredError { .. },
                    ..
                }
            ));
        }

        #[rstest]
        #[case("origin-nginx-403-behind-cloudflare.http")]
        #[case("origin-plain-forbidden-behind-cloudflare.http")]
        fn forbidden_from_the_site_behind_cloudflare(#[case] file_name: &str) {
            assert!(matches!(
                try_parse(file_name),
                WpApiError::RequestExecutionFailed {
                    reason: RequestExecutionErrorReason::HttpForbiddenError { .. },
                    ..
                }
            ));
        }
    }

    #[test]
    fn test_exported_functions_delegate_to_inherent_methods() {
        let unreachable = non_existent_site();
        let offline = device_is_offline();

        assert!(request_execution_error_reason_is_site_unreachable(
            &unreachable
        ));
        assert!(!request_execution_error_reason_is_device_offline(
            &unreachable
        ));

        assert!(request_execution_error_reason_is_device_offline(&offline));
        assert!(!request_execution_error_reason_is_site_unreachable(
            &offline
        ));

        // A failed connection is also site-unreachable (the exported fn delegates
        // to the broadened inherent method), but not device-offline.
        assert!(request_execution_error_reason_is_site_unreachable(
            &connection_error()
        ));
        assert!(!request_execution_error_reason_is_device_offline(
            &connection_error()
        ));
    }

    /// A 413 from the web server or a proxy in front of the site (Cloudflare, nginx) has an HTML
    /// body, so it can't parse as a `WpError`. It still has to tell the user why the upload failed.
    #[test]
    fn test_html_413_is_unknown_error_with_too_large_message() {
        use wp_localization::{WpLocale, WpLocalizable};
        let response = crate::unit_test_common::wp_network_response_from_json(
            "<html><head><title>413 Request Entity Too Large</title></head></html>",
            413,
        );
        let error = WpApiError::try_parse(&response).expect("a 413 is an error");

        assert!(matches!(
            error,
            WpApiError::UnknownError {
                status_code: 413,
                ..
            }
        ));
        assert_eq!(error.status_code(), Some(413));
        assert_eq!(
            error.localize(Some(WpLocale::from("en-US"))),
            "The file is too large for this site's server to accept."
        );
    }

    /// WordPress's own JSON rejection of an oversized file keeps its own message.
    #[test]
    fn test_wp_error_413_keeps_site_message() {
        use wp_localization::{WpLocale, WpLocalizable};
        let response = crate::unit_test_common::wp_network_response_from_json(
            r#"{"code":"rest_upload_file_too_big","message":"This file is too big."}"#,
            413,
        );
        let error = WpApiError::try_parse(&response).expect("a 413 is an error");

        assert!(matches!(
            error,
            WpApiError::WpError {
                status_code: 413,
                ..
            }
        ));
        assert_eq!(
            error.localize(Some(WpLocale::from("en-US"))),
            "This file is too big."
        );
    }

    /// Other unparsed errors keep the generic message.
    #[test]
    fn test_html_500_keeps_generic_message() {
        use wp_localization::{WpLocale, WpLocalizable};
        let response = crate::unit_test_common::wp_network_response_from_json("<html></html>", 500);
        let error = WpApiError::try_parse(&response).expect("a 500 is an error");

        assert_eq!(
            error.localize(Some(WpLocale::from("en-US"))),
            "Something went wrong."
        );
    }
}
