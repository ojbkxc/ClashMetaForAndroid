//! Independent, local-document-only native preview contract.
//! No user data, platform operations, browser plug-in ABI or I/O.
#![forbid(unsafe_code)]

#[cfg(feature = "origin-policy")]
pub mod origin;

pub const DOCUMENT: &str = include_str!("../fixtures/local-preview.html");
pub const CAPABILITY_MANIFEST: &str = include_str!("../fixtures/capability-manifest.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Capability {
    RenderBundledDocument,
    RemoteNavigation,
    BrowserStorage,
    DevicePermissions,
    Downloads,
    NativeBridge,
    ProxyControl,
    ManagementCredentials,
    GuestExecution,
}

/// The built-in preview's only permission. This has no authority to approve
/// a signed business plugin or change proxy configuration.
pub fn permits(capability: Capability) -> bool {
    capability == Capability::RenderBundledDocument
}

pub fn invocation_requested(args: &[&str]) -> bool {
    args == ["--show-local-preview"]
}

/// A one-shot host-local review result consumed as a value; do not expose
/// this constructor to guest or webpage code. This is not an OS grant.
#[derive(Debug, PartialEq, Eq)]
pub struct LocalPreviewGrant(());

pub fn review_local_preview(args: &[&str], confirmation: &str) -> Option<LocalPreviewGrant> {
    if invocation_requested(args) && confirmation == "PREVIEW" {
        Some(LocalPreviewGrant(()))
    } else {
        None
    }
}

impl LocalPreviewGrant {
    pub fn into_document(self) -> &'static str {
        DOCUMENT
    }
}

/// For loadHTMLString/NavigateToString only. If an engine needs another
/// initial URL, that target must fail rather than widen this allowlist.
pub fn allows_navigation(url: &str) -> bool {
    url == "about:blank"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_exact_review_required() {
        for args in [&[][..], &["--show-local-preview", "anything"][..], &["https://invalid.example"][..]] {
            assert!(review_local_preview(args, "PREVIEW").is_none());
        }
        assert!(review_local_preview(&["--show-local-preview"], "yes").is_none());
        assert_eq!(
            review_local_preview(&["--show-local-preview"], "PREVIEW").unwrap().into_document(),
            DOCUMENT
        );
    }

    #[test]
    fn only_exact_neutral_bootstrap_navigation_is_accepted() {
        assert!(allows_navigation("about:blank"));
        for uri in ["about:blank#fragment", "file:///tmp/data", "https://example.invalid/",
                    "http://127.0.0.1:1234/", "data:text/html,unknown", "javascript:void(0)",
                    "blob:null/id", "about:srcdoc", "ABOUT:blank"] {
            assert!(!allows_navigation(uri));
        }
    }

    #[test]
    fn no_ambient_browser_privileges_or_guest_execution() {
        assert!(permits(Capability::RenderBundledDocument));
        for denied in [Capability::RemoteNavigation, Capability::BrowserStorage, Capability::DevicePermissions,
                       Capability::Downloads, Capability::NativeBridge, Capability::ProxyControl,
                       Capability::ManagementCredentials, Capability::GuestExecution] {
            assert!(!permits(denied));
        }
    }
}
