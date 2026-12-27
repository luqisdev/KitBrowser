use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CROSS_ORIGIN_REDIRECT,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_NO_RANGE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED,
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN, COREWEBVIEW2_DOWNLOAD_STATE,
    COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED, COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
    COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL, COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT,
    CreateCoreWebView2EnvironmentWithOptions, ICoreWebView2, ICoreWebView2_4, ICoreWebView2_8,
    ICoreWebView2_28, ICoreWebView2BytesReceivedChangedEventHandler, ICoreWebView2Controller,
    ICoreWebView2CreateCoreWebView2ControllerCompletedHandler, ICoreWebView2Deferral,
    ICoreWebView2DocumentTitleChangedEventHandler, ICoreWebView2DownloadOperation,
    ICoreWebView2DownloadStartingEventArgs, ICoreWebView2DownloadStartingEventHandler,
    ICoreWebView2Environment, ICoreWebView2Environment10, ICoreWebView2Environment15,
    ICoreWebView2EnvironmentOptions, ICoreWebView2Find,
    ICoreWebView2FindActiveMatchIndexChangedEventHandler,
    ICoreWebView2FindMatchCountChangedEventHandler, ICoreWebView2FindOptions,
    ICoreWebView2FindStartCompletedHandler, ICoreWebView2HistoryChangedEventHandler,
    ICoreWebView2IsDocumentPlayingAudioChangedEventHandler,
    ICoreWebView2IsMutedChangedEventHandler, ICoreWebView2NavigationCompletedEventArgs,
    ICoreWebView2NavigationCompletedEventArgs2, ICoreWebView2NavigationCompletedEventHandler,
    ICoreWebView2NavigationStartingEventArgs, ICoreWebView2NavigationStartingEventHandler,
    ICoreWebView2NewWindowRequestedEventArgs, ICoreWebView2NewWindowRequestedEventHandler,
    ICoreWebView2SourceChangedEventArgs, ICoreWebView2SourceChangedEventHandler,
    ICoreWebView2StateChangedEventHandler, ICoreWebView2WebMessageReceivedEventArgs,
    ICoreWebView2WebMessageReceivedEventHandler, ICoreWebView2WebResourceRequestedEventArgs,
    ICoreWebView2WebResourceRequestedEventHandler,
};
use webview2_com::{
    AddScriptToExecuteOnDocumentCreatedCompletedHandler, BytesReceivedChangedEventHandler,
    CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DocumentTitleChangedEventHandler,
    DownloadStartingEventHandler, ExecuteScriptCompletedHandler,
    FindActiveMatchIndexChangedEventHandler, FindMatchCountChangedEventHandler,
    FindStartCompletedHandler, HistoryChangedEventHandler,
    IsDocumentPlayingAudioChangedEventHandler, IsMutedChangedEventHandler,
    NavigationCompletedEventHandler, NavigationStartingEventHandler,
    NewWindowRequestedEventHandler, SourceChangedEventHandler, StateChangedEventHandler,
    WebMessageReceivedEventHandler, WebResourceRequestedEventHandler, pwstr_from_str, take_pwstr,
};
use windows::Win32::Foundation::{HWND, RECT};
use windows_core::{BOOL, Interface, PCWSTR};

use crate::bench::TelemetryLogger;
use crate::tabs::TabId;

pub enum WebViewEvent {
    EnvironmentCreated {
        result: Result<ICoreWebView2Environment, String>,
    },
    ControllerCreated {
        tab_id: TabId,
        epoch: u64,
        result: Result<ICoreWebView2Controller, String>,
    },
    NavigationStarting {
        tab_id: TabId,
        epoch: u64,
        navigation_id: u64,
        uri: String,
    },
    SourceChanged {
        tab_id: TabId,
        epoch: u64,
        uri: String,
        is_new_document: bool,
    },
    HistoryChanged {
        tab_id: TabId,
        epoch: u64,
    },
    DocumentTitleChanged {
        tab_id: TabId,
        epoch: u64,
        title: String,
    },
    AudioStateChanged {
        tab_id: TabId,
        epoch: u64,
        is_playing_audio: bool,
        is_muted: bool,
    },
    NavigationCompleted {
        tab_id: TabId,
        epoch: u64,
        navigation_id: u64,
        is_success: bool,
        web_error_status: i32,
        http_status_code: i32,
        uri: String,
        title: String,
    },
    WebMessageReceived {
        tab_id: TabId,
        epoch: u64,
        source: String,
        message: String,
    },
    NewWindowRequested {
        tab_id: TabId,
        epoch: u64,
        uri: String,
        is_user_initiated: bool,
    },
    PermissionDecided {
        origin: String,
        kind: crate::permissions::SitePermissionKind,
        allowed: bool,
    },
    ResourceBlocked {
        tab_id: TabId,
        epoch: u64,
        url: String,
    },
    SiteDataCleared {
        origin: String,
        cleared_cookies: usize,
        storage_cleared: bool,
        ok: bool,
    },
    BrowsingDataCleared {
        ok: bool,
    },
    FindMatchStateChanged {
        tab_id: TabId,
        epoch: u64,
        find_seq: u64,
        active_match_index: i32,
        match_count: i32,
    },
    DownloadStarting {
        tab_id: TabId,
        epoch: u64,
        download_id: u64,
        uri: String,
        default_result_path: String,
        total_bytes: Option<u64>,
        operation: ICoreWebView2DownloadOperation,
        args: ICoreWebView2DownloadStartingEventArgs,
        deferral: Option<ICoreWebView2Deferral>,
        bytes_token: i64,
        state_token: i64,
    },
    DownloadProgressChanged {
        tab_id: TabId,
        epoch: u64,
        download_id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
    },
    DownloadStateChanged {
        tab_id: TabId,
        epoch: u64,
        download_id: u64,
        state: i32,
        interrupt_reason: i32,
        bytes_received: u64,
        total_bytes: Option<u64>,
        result_file_path: String,
        can_resume: bool,
    },
    ScreenshotSaved {
        path: std::path::PathBuf,
        ok: bool,
        error: Option<String>,
    },
    ScreenshotCopied {
        ok: bool,
        error: Option<String>,
    },
    FullScreenElementChanged {
        tab_id: TabId,
        epoch: u64,
        is_fullscreen: bool,
    },
    SplitControllerCreated {
        result: Result<ICoreWebView2Controller, String>,
    },
    SplitStateChanged {
        uri: String,
        title: String,
    },
    PageSaved {
        path: std::path::PathBuf,
        ok: bool,
        error: Option<String>,
    },
    PermissionPromptRequested {
        origin: String,
        kind: crate::permissions::SitePermissionKind,
        args: webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2PermissionRequestedEventArgs,
        deferral: Option<ICoreWebView2Deferral>,
    },
}

pub fn format_download_interrupt_reason(reason: i32) -> &'static str {
    match COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON(reason) {
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NONE => "NONE",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_FAILED => "FILE_FAILED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_ACCESS_DENIED => "FILE_ACCESS_DENIED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NO_SPACE => "FILE_NO_SPACE",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_NAME_TOO_LONG => "FILE_NAME_TOO_LONG",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_LARGE => "FILE_TOO_LARGE",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_MALICIOUS => "FILE_MALICIOUS",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TRANSIENT_ERROR => "FILE_TRANSIENT_ERROR",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_BLOCKED_BY_POLICY => "FILE_BLOCKED_BY_POLICY",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_SECURITY_CHECK_FAILED => {
            "FILE_SECURITY_CHECK_FAILED"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_TOO_SHORT => "FILE_TOO_SHORT",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_FILE_HASH_MISMATCH => "FILE_HASH_MISMATCH",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_FAILED => "NETWORK_FAILED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_TIMEOUT => "NETWORK_TIMEOUT",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_DISCONNECTED => "NETWORK_DISCONNECTED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_SERVER_DOWN => "NETWORK_SERVER_DOWN",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_NETWORK_INVALID_REQUEST => "NETWORK_INVALID_REQUEST",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FAILED => "SERVER_FAILED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_NO_RANGE => "SERVER_NO_RANGE",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_BAD_CONTENT => "SERVER_BAD_CONTENT",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNAUTHORIZED => "SERVER_UNAUTHORIZED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CERTIFICATE_PROBLEM => {
            "SERVER_CERTIFICATE_PROBLEM"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_FORBIDDEN => "SERVER_FORBIDDEN",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_UNEXPECTED_RESPONSE => {
            "SERVER_UNEXPECTED_RESPONSE"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CONTENT_LENGTH_MISMATCH => {
            "SERVER_CONTENT_LENGTH_MISMATCH"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_SERVER_CROSS_ORIGIN_REDIRECT => {
            "SERVER_CROSS_ORIGIN_REDIRECT"
        }
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED => "USER_CANCELED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_SHUTDOWN => "USER_SHUTDOWN",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED => "USER_PAUSED",
        COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_DOWNLOAD_PROCESS_CRASHED => {
            "DOWNLOAD_PROCESS_CRASHED"
        }
        _ => "UNKNOWN_INTERRUPT_REASON",
    }
}

pub struct LiveController {
    pub tab_id: TabId,
    pub epoch: u64,
    pub shared_epoch: Rc<Cell<u64>>,
    pub controller: ICoreWebView2Controller,
    pub webview: ICoreWebView2,
    pub nav_starting_token: i64,
    pub source_changed_token: i64,
    pub history_changed_token: i64,
    pub title_changed_token: i64,
    pub nav_completed_token: i64,
    pub web_message_token: i64,
    pub new_window_token: i64,
    pub download_starting_token: Option<i64>,
    pub web_resource_token: Option<i64>,
    pub audio_playing_token: Option<i64>,
    pub muted_changed_token: Option<i64>,
    pub find_controller: Option<ICoreWebView2Find>,
    pub find_options: Option<ICoreWebView2FindOptions>,
    pub find_active_match_token: Option<i64>,
    pub find_match_count_token: Option<i64>,
    pub active_find_seq: Rc<Cell<u64>>,
}

const TOP_LEVEL_SCROLL_TRACKER_SCRIPT: &str = r#"(function(){
if (window !== window.top) return;
var pending = false;
var lastSent = 0;
function postScroll() {
    pending = false;
    lastSent = Date.now();
    try {
        if (window.chrome && window.chrome.webview) {
            var sx = Math.max(0, Math.round(window.scrollX || window.pageXOffset || 0));
            var sy = Math.max(0, Math.round(window.scrollY || window.pageYOffset || 0));
            window.chrome.webview.postMessage('KITBW_SCROLL:' + sx + ':' + sy + ':' + location.href);
        }
    } catch (e) {}
}
window.addEventListener('load', function() {
    requestAnimationFrame(postScroll);
}, { passive: true });
var lastMediaSent = 0;
function getKitbwMediaKey(v) {
    try {
        if (location.hostname && location.hostname.indexOf('youtube.') >= 0) {
            var vid = new URL(location.href).searchParams.get('v');
            if (vid) return 'yt:' + vid;
        }
        return (v && v.currentSrc) ? String(v.currentSrc) : (location.pathname + location.search);
    } catch (e) {
        return location.pathname + location.search;
    }
}
function postMedia(force) {
    try {
        if (!window.chrome || !window.chrome.webview) return;
        var now = Date.now();
        if (!force && now - lastMediaSent < 900) return;
        var v = document.querySelector('video');
        if (!v || !isFinite(v.currentTime)) return;
        lastMediaSent = now;
        var playing = (!v.paused && !v.ended) ? '1' : '0';
        var t = v.ended ? 0 : Math.max(0, Number(v.currentTime.toFixed(2)));
        var key = encodeURIComponent(getKitbwMediaKey(v));
        window.chrome.webview.postMessage('KITBW_MEDIA:' + t + ':' + playing + ':' + key + ':' + location.href);
    } catch (e) {}
}
window.__kitbw_post_media = function() { postMedia(true); };
window.__kitbw_media_key = getKitbwMediaKey;
document.addEventListener('timeupdate', function() { postMedia(false); }, true);
document.addEventListener('pause', function() { postMedia(true); }, true);
document.addEventListener('seeked', function() { postMedia(true); }, true);
document.addEventListener('ended', function() { postMedia(true); }, true);
window.addEventListener('pagehide', function() { postMedia(true); }, { passive: true });
document.addEventListener('visibilitychange', function() {
    if (document.hidden) postMedia(true);
});
window.addEventListener('scroll', function() {
    if (!pending) {
        pending = true;
        var elapsed = Date.now() - lastSent;
        if (elapsed >= 60) {
            requestAnimationFrame(postScroll);
        } else {
            setTimeout(function() { requestAnimationFrame(postScroll); }, 60 - elapsed);
        }
    }
}, { passive: true });
window.addEventListener('submit', function(e) {
    try {
        var form = e && e.target;
        if (form && form.method && String(form.method).toUpperCase() === 'POST') {
            if (window.chrome && window.chrome.webview) {
                window.chrome.webview.postMessage('KITBW_NON_IDEMPOTENT_POST:' + (form.action || location.href));
            }
        }
    } catch (err) {}
}, true);
try {
    if (window.HTMLFormElement && window.HTMLFormElement.prototype && window.HTMLFormElement.prototype.submit) {
        var origSubmit = window.HTMLFormElement.prototype.submit;
        window.HTMLFormElement.prototype.submit = function() {
            try {
                if (this.method && String(this.method).toUpperCase() === 'POST') {
                    if (window.chrome && window.chrome.webview) {
                        window.chrome.webview.postMessage('KITBW_NON_IDEMPOTENT_POST:' + (this.action || location.href));
                    }
                }
            } catch (err) {}
            return origSubmit.apply(this, arguments);
        };
    }
} catch (err) {}
function onUserScrollIntent() {
    try {
        window.__kitbw_user_scrolled = true;
        if (window.chrome && window.chrome.webview) {
            window.chrome.webview.postMessage('KITBW_USER_SCROLL_INTENT:' + location.href);
        }
    } catch (e) {}
}
window.addEventListener('wheel', onUserScrollIntent, { passive: true });
window.addEventListener('touchmove', onUserScrollIntent, { passive: true });
window.addEventListener('mousedown', function(e) {
    if (e && e.clientX >= document.documentElement.clientWidth) {
        onUserScrollIntent();
    }
}, { passive: true });
window.addEventListener('keydown', function(e) {
    if (!e) return;
    var k = e.key;
    if (e.altKey && (k === 'ArrowLeft' || k === 'ArrowRight')) {
        var tag = (e.target && e.target.tagName) ? String(e.target.tagName).toUpperCase() : '';
        var editable = (tag === 'INPUT' || tag === 'TEXTAREA' || (e.target && e.target.isContentEditable));
        if (!editable && window.chrome && window.chrome.webview) {
            e.preventDefault();
            window.chrome.webview.postMessage(k === 'ArrowLeft' ? 'KITBW_SHORTCUT_BACK' : 'KITBW_SHORTCUT_FORWARD');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (k === 'f' || k === 'F')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_FIND');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (k === 'd' || k === 'D')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_BOOKMARK_PAGE');
            return;
        }
    }
    if (((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'o' || k === 'O')) ||
        (e.altKey && !e.ctrlKey && !e.shiftKey && (k === 'b' || k === 'B'))) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_BOOKMARKS_PANEL');
            return;
        }
    }
    if (((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (k === 'h' || k === 'H')) ||
        (e.altKey && !e.ctrlKey && !e.shiftKey && (k === 'h' || k === 'H'))) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_HISTORY_PANEL');
            return;
        }
    }
    if (((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (k === 'j' || k === 'J')) ||
        (e.altKey && !e.ctrlKey && !e.shiftKey && (k === 'j' || k === 'J'))) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_DOWNLOADS_PANEL');
            return;
        }
    }
    if (((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && k === ',') ||
        (e.altKey && !e.ctrlKey && !e.shiftKey && (k === 's' || k === 'S'))) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_SETTINGS_PANEL');
            return;
        }
    }
    if ((e.altKey && !e.ctrlKey && !e.shiftKey && (k === 'm' || k === 'M' || k === 'e' || k === 'E')) ||
        (!e.ctrlKey && !e.altKey && !e.shiftKey && k === 'F10')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_BROWSER_MENU');
            return;
        }
    }
    if (e.ctrlKey && !e.altKey && k === 'Tab') {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage(e.shiftKey ? 'KITBW_SHORTCUT_PREV_TAB' : 'KITBW_SHORTCUT_NEXT_TAB');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'ArrowLeft' || k === 'ArrowRight')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage(k === 'ArrowLeft' ? 'KITBW_SHORTCUT_MOVE_TAB_LEFT' : 'KITBW_SHORTCUT_MOVE_TAB_RIGHT');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && (k === 'p' || k === 'P')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_PRINT');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'a' || k === 'A')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_TAB_SEARCH');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'b' || k === 'B')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_BOOKMARKS_BAR');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'n' || k === 'N')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_NEW_PRIVATE');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'b' || k === 'B')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_BOOKMARKS_BAR');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'n' || k === 'N')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_NEW_PRIVATE');
            return;
        }
    }
    if (!e.ctrlKey && !e.altKey && !e.shiftKey && k === 'F11') {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_FULLSCREEN');
            return;
        }
    }
    if ((!e.ctrlKey && !e.altKey && !e.shiftKey && k === 'F12') ||
        ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 'i' || k === 'I'))) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_DEVTOOLS');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && (k === 'u' || k === 'U')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_VIEW_SOURCE');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && !e.altKey && (k === '+' || k === '=' || k === '-' || k === '_' || k === '0')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            var zmsg = (k === '0') ? 'KITBW_SHORTCUT_ZOOM_RESET' : ((k === '-' || k === '_') ? 'KITBW_SHORTCUT_ZOOM_OUT' : 'KITBW_SHORTCUT_ZOOM_IN');
            window.chrome.webview.postMessage(zmsg);
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && !e.altKey && (k === 't' || k === 'T')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_REOPEN_TAB');
            return;
        }
    }
    if (!e.ctrlKey && !e.altKey && k === 'F3') {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage(e.shiftKey ? 'KITBW_SHORTCUT_FIND_PREV' : 'KITBW_SHORTCUT_FIND_NEXT');
            return;
        }
    }
    if (!e.ctrlKey && !e.altKey && !e.shiftKey && k === 'Escape') {
        if (window.chrome && window.chrome.webview) {
            window.chrome.webview.postMessage('KITBW_SHORTCUT_ESCAPE');
        }
    }
    if (e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey && (k === 'p' || k === 'P')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_PIP');
            return;
        }
    }
    if ((e.ctrlKey || e.metaKey) && e.altKey && !e.shiftKey && (k === 's' || k === 'S')) {
        if (window.chrome && window.chrome.webview) {
            e.preventDefault();
            e.stopPropagation();
            window.chrome.webview.postMessage('KITBW_SHORTCUT_SCREENSHOT_CLIPBOARD');
            return;
        }
    }
    if (k === 'ArrowDown' || k === 'ArrowUp' || k === 'PageDown' || k === 'PageUp' || k === 'Home' || k === 'End' || k === ' ') {
        onUserScrollIntent();
    }
}, false);

// Link preview status bar pill on hover
(function(){
    var pill = null;
    var lastUrl = '';
    function ensurePill(){
        if (pill && document.documentElement && document.documentElement.contains(pill)) return pill;
        if (!document.documentElement) return null;
        pill = document.createElement('div');
        pill.id = '__kitbw_status_pill';
        pill.style.cssText = 'position:fixed;left:6px;bottom:6px;z-index:2147483647;max-width:48vw;padding:3px 9px;border-radius:6px;background:rgba(20,22,30,0.92);color:#E6E8F0;border:1px solid rgba(255,255,255,0.12);font:12px/1.35 "Segoe UI",system-ui,sans-serif;white-space:nowrap;overflow:hidden;text-overflow:ellipsis;pointer-events:none;box-shadow:0 2px 8px rgba(0,0,0,0.35);display:none;';
        document.documentElement.appendChild(pill);
        return pill;
    }
    function hidePill(){
        if (pill) pill.style.display = 'none';
        lastUrl = '';
    }
    document.addEventListener('mouseover', function(e){
        var el = e.target && e.target.closest ? e.target.closest('a[href]') : null;
        var href = el && el.href ? el.href : '';
        if (!href || href === lastUrl) {
            if (!href) hidePill();
            return;
        }
        var p = ensurePill();
        if (!p) return;
        lastUrl = href;
        p.textContent = href;
        p.style.display = 'block';
    }, true);
    document.addEventListener('mouseout', function(e){
        if (!e.relatedTarget || !(e.relatedTarget.closest && e.relatedTarget.closest('a[href]'))) {
            hidePill();
        }
    }, true);
    document.addEventListener('mousedown', hidePill, true);
    window.addEventListener('blur', hidePill);
})();
})();"#;

impl LiveController {
    pub fn set_epoch(&mut self, epoch: u64) {
        self.epoch = epoch;
        self.shared_epoch.set(epoch);
    }

    pub fn set_bounds(&self, bounds: RECT) {
        unsafe {
            let _ = self.controller.SetBounds(bounds);
            let _ = self.controller.SetIsVisible(true);
        }
    }

    pub fn set_bounds_with_visibility(&self, bounds: RECT, visible: bool) {
        unsafe {
            let _ = self.controller.SetBounds(bounds);
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    pub fn set_visible(&self, visible: bool) {
        unsafe {
            let _ = self.controller.SetIsVisible(visible);
        }
    }

    pub fn set_zoom_factor(&self, zoom: f64) {
        let clamped = zoom.clamp(0.25, 4.0);
        unsafe {
            let _ = self.controller.SetZoomFactor(clamped);
        }
    }

    pub fn set_muted(&self, muted: bool) -> bool {
        if let Ok(wv8) = self.webview.cast::<ICoreWebView2_8>() {
            return unsafe { wv8.SetIsMuted(muted) }.is_ok();
        }
        false
    }

    pub fn show_print_ui(&self) {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER, ICoreWebView2_16,
        };
        use windows_core::Interface;
        if let Ok(wv16) = self.webview.cast::<ICoreWebView2_16>() {
            let ok = unsafe { wv16.ShowPrintUI(COREWEBVIEW2_PRINT_DIALOG_KIND_BROWSER) }.is_ok();
            if ok {
                return;
            }
        }
        self.execute_script_fire_and_forget("window.print();");
    }

    pub fn toggle_reader_mode(&self) {
        let script = r#"(function(){
var id='__kitbw_reader_overlay';
var existing=document.getElementById(id);
if(existing){
  existing.remove();
  if(document.body)document.body.style.overflow='';
  return;
}
var root=document.querySelector('article')||document.querySelector('main')||document.body;
if(!root)return;
var blocks=root.querySelectorAll('h1,h2,h3,h4,p,blockquote,pre,ul,ol');
var ov=document.createElement('div');
ov.id=id;
ov.style.cssText='position:fixed;inset:0;z-index:2147483647;background:#16161e;color:#e6e6f2;overflow-y:auto;padding:36px 20px 64px;font-family:"Segoe UI",system-ui,sans-serif;';
var bar=document.createElement('div');
bar.style.cssText='max-width:720px;margin:0 auto 24px;display:flex;justify-content:space-between;align-items:center;padding-bottom:12px;border-bottom:1px solid #2e2e3e;font-size:13px;color:#9d9db5;';
var lbl=document.createElement('span');
lbl.textContent='KitBrowser Reader Mode';
var btn=document.createElement('button');
btn.textContent='Exit Reader Mode (Alt+R)';
btn.style.cssText='background:#2b2b3d;color:#e6e6f2;border:1px solid #44445c;border-radius:6px;padding:6px 12px;cursor:pointer;font-size:12px;';
btn.onclick=function(){ov.remove();if(document.body)document.body.style.overflow='';};
bar.appendChild(lbl);bar.appendChild(btn);
ov.appendChild(bar);
var art=document.createElement('article');
art.style.cssText='max-width:720px;margin:0 auto;font-size:18px;line-height:1.75;';
var title=document.createElement('h1');
title.textContent=document.title||'Article';
title.style.cssText='font-size:30px;line-height:1.3;margin:0 0 20px;color:#ffffff;';
art.appendChild(title);
var count=0;
for(var i=0;i<blocks.length&&count<250;i++){
  var el=blocks[i];
  var txt=(el.innerText||'').trim();
  if(txt.length<20&&el.tagName!=='H1'&&el.tagName!=='H2'&&el.tagName!=='PRE')continue;
  var clone=el.cloneNode(true);
  clone.removeAttribute('style');clone.removeAttribute('class');
  if(el.tagName==='PRE'){clone.style.cssText='background:#1f1f2b;padding:14px;border-radius:8px;overflow-x:auto;font-size:14px;';}
  else if(el.tagName==='BLOCKQUOTE'){clone.style.cssText='border-left:3px solid #9b87f5;margin:16px 0;padding-left:16px;color:#c5c5dc;';}
  else if(el.tagName[0]==='H'){clone.style.cssText='margin:26px 0 12px;color:#f5f5ff;line-height:1.35;';}
  else{clone.style.cssText='margin:0 0 16px;';}
  art.appendChild(clone);
  count++;
}
if(count===0){
  var p=document.createElement('p');
  p.textContent=(root.innerText||'').slice(0,12000);
  art.appendChild(p);
}
ov.appendChild(art);
if(document.body)document.body.style.overflow='hidden';
document.documentElement.appendChild(ov);
})();"#;
        self.execute_script_fire_and_forget(script);
    }

    pub fn open_devtools(&self) -> bool {
        unsafe { self.webview.OpenDevToolsWindow().is_ok() }
    }

    pub fn toggle_picture_in_picture(&self) -> bool {
        let script = pwstr_from_str(
            r#"(function(){
if(document.pictureInPictureElement){document.exitPictureInPicture().catch(function(){});return true;}
var vids=Array.prototype.slice.call(document.querySelectorAll('video'));
var v=vids.find(function(x){return !x.paused && !x.ended && x.readyState>=1;})||vids.find(function(x){return x.readyState>=1;})||vids[0];
if(v && v.requestPictureInPicture){v.requestPictureInPicture().catch(function(){});return true;}
return false;
})()"#,
        );
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview
                .ExecuteScript(PCWSTR(script.as_ptr()), &handler)
                .is_ok()
        }
    }

    pub fn execute_script(&self, js: &str) -> bool {
        let script = pwstr_from_str(js);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview
                .ExecuteScript(PCWSTR(script.as_ptr()), &handler)
                .is_ok()
        }
    }

    pub fn toggle_media_playback(&self) -> bool {
        let script = pwstr_from_str(
            r#"(function(){
var media=Array.prototype.slice.call(document.querySelectorAll('video,audio'));
var playing=media.filter(function(m){return !m.paused && !m.ended;});
if(playing.length>0){playing.forEach(function(m){try{m.pause();}catch(_){}});return true;}
var first=media.find(function(m){return m.readyState>=1;})||media[0];
if(first){try{var p=first.play();if(p&&p.catch)p.catch(function(){});return true;}catch(_){}}
return false;
})()"#,
        );
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            self.webview
                .ExecuteScript(PCWSTR(script.as_ptr()), &handler)
                .is_ok()
        }
    }

    pub fn capture_preview_to_clipboard(&self, sink: &EventSink) -> bool {
        use webview2_com::CapturePreviewCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::Com::STREAM_SEEK_SET;
        use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;

        let sink = Rc::clone(sink);
        let Ok(stream) = (unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }) else {
            sink(WebViewEvent::ScreenshotCopied {
                ok: false,
                error: Some("Could not allocate screenshot stream.".to_string()),
            });
            return false;
        };
        let stream_cb = stream.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |res| {
            match res {
                Ok(()) => {
                    unsafe {
                        let _ = stream_cb.Seek(0, STREAM_SEEK_SET, None);
                    }
                    match copy_istream_png_to_clipboard(&stream_cb) {
                        Ok(()) => sink(WebViewEvent::ScreenshotCopied {
                            ok: true,
                            error: None,
                        }),
                        Err(e) => sink(WebViewEvent::ScreenshotCopied {
                            ok: false,
                            error: Some(e),
                        }),
                    }
                }
                Err(e) => sink(WebViewEvent::ScreenshotCopied {
                    ok: false,
                    error: Some(format!("CapturePreview failed: {e}")),
                }),
            }
            Ok(())
        }));
        unsafe {
            self.webview
                .CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
                .is_ok()
        }
    }

    pub fn capture_preview_to_png(&self, path: std::path::PathBuf, sink: EventSink) -> bool {
        use webview2_com::CapturePreviewCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG;
        use windows::Win32::Foundation::HGLOBAL;
        use windows::Win32::System::Com::StructuredStorage::CreateStreamOnHGlobal;
        use windows::Win32::System::Com::{STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET};

        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let Ok(stream) = (unsafe { CreateStreamOnHGlobal(HGLOBAL::default(), true) }) else {
            sink(WebViewEvent::ScreenshotSaved {
                path,
                ok: false,
                error: Some("Could not allocate screenshot stream.".to_string()),
            });
            return false;
        };
        let path_cb = path;
        let stream_cb = stream.clone();
        let handler = CapturePreviewCompletedHandler::create(Box::new(move |res| {
            match res {
                Ok(()) => {
                    let mut stat = STATSTG::default();
                    let write_res = unsafe {
                        let _ = stream_cb.Stat(&mut stat, STATFLAG_NONAME);
                        let total = stat.cbSize as usize;
                        let _ = stream_cb.Seek(0, STREAM_SEEK_SET, None);
                        let mut buf = vec![0u8; total];
                        let mut read = 0u32;
                        let hr =
                            stream_cb.Read(buf.as_mut_ptr().cast(), total as u32, Some(&mut read));
                        if hr.is_ok() {
                            buf.truncate(read as usize);
                            std::fs::write(&path_cb, &buf).map_err(|e| e.to_string())
                        } else {
                            Err(format!("Stream read failed: {hr:?}"))
                        }
                    };
                    match write_res {
                        Ok(()) => sink(WebViewEvent::ScreenshotSaved {
                            path: path_cb,
                            ok: true,
                            error: None,
                        }),
                        Err(e) => sink(WebViewEvent::ScreenshotSaved {
                            path: path_cb,
                            ok: false,
                            error: Some(e),
                        }),
                    }
                }
                Err(e) => sink(WebViewEvent::ScreenshotSaved {
                    path: path_cb,
                    ok: false,
                    error: Some(format!("CapturePreview failed: {e}")),
                }),
            }
            Ok(())
        }));
        unsafe {
            self.webview
                .CapturePreview(
                    COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
                    &stream,
                    &handler,
                )
                .is_ok()
        }
    }

    pub fn save_page_as_html(&self, path: std::path::PathBuf, sink: EventSink) -> bool {
        let path_cb = path;
        let script =
            pwstr_from_str("document.documentElement ? document.documentElement.outerHTML : ''");
        let handler = ExecuteScriptCompletedHandler::create(Box::new(move |err, result| {
            if let Err(e) = err {
                sink(WebViewEvent::PageSaved {
                    path: path_cb,
                    ok: false,
                    error: Some(format!("ExecuteScript failed: {e}")),
                });
                return Ok(());
            }
            let raw = result;
            let html = decode_json_string_literal(&raw);
            let full = if html
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("<!doctype")
            {
                html
            } else {
                format!("<!DOCTYPE html>\n{html}")
            };
            match std::fs::write(&path_cb, full.as_bytes()) {
                Ok(()) => sink(WebViewEvent::PageSaved {
                    path: path_cb,
                    ok: true,
                    error: None,
                }),
                Err(e) => sink(WebViewEvent::PageSaved {
                    path: path_cb,
                    ok: false,
                    error: Some(format!("Write failed: {e}")),
                }),
            }
            Ok(())
        }));
        unsafe {
            self.webview
                .ExecuteScript(PCWSTR(script.as_ptr()), &handler)
                .is_ok()
        }
    }

    pub fn clear_browsing_data_with_completion(
        &self,
        clear_cookies: bool,
        clear_cache: bool,
        sink: EventSink,
    ) -> bool {
        use webview2_com::ClearBrowsingDataCompletedHandler;
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_BROWSING_DATA_KINDS, COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE,
            COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES, COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE,
            ICoreWebView2_13, ICoreWebView2Profile2,
        };
        use windows_core::Interface;
        let Ok(wv13) = self.webview.cast::<ICoreWebView2_13>() else {
            return false;
        };
        let Ok(profile) = (unsafe { wv13.Profile() }) else {
            return false;
        };
        let Ok(profile2) = profile.cast::<ICoreWebView2Profile2>() else {
            return false;
        };
        let mut kinds = COREWEBVIEW2_BROWSING_DATA_KINDS(0);
        if clear_cookies {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_COOKIES
                | COREWEBVIEW2_BROWSING_DATA_KINDS_ALL_DOM_STORAGE;
        }
        if clear_cache {
            kinds |= COREWEBVIEW2_BROWSING_DATA_KINDS_DISK_CACHE;
        }
        if kinds.0 == 0 {
            return false;
        }
        let handler = ClearBrowsingDataCompletedHandler::create(Box::new(move |res| {
            sink(WebViewEvent::BrowsingDataCleared { ok: res.is_ok() });
            Ok(())
        }));
        unsafe { profile2.ClearBrowsingData(kinds, &handler) }.is_ok()
    }

    pub fn clear_site_data_for_origin(&self, origin: &str, sink: EventSink) -> bool {
        clear_webview_site_data_for_origin(&self.webview, origin, &sink)
    }

    pub fn execute_script_fire_and_forget(&self, js: &str) {
        let wide = pwstr_from_str(js);
        let handler = ExecuteScriptCompletedHandler::create(Box::new(|_err, _res| Ok(())));
        unsafe {
            let _ = self.webview.ExecuteScript(PCWSTR(wide.as_ptr()), &handler);
        }
    }

    pub fn restore_media_checkpoint(&self, media_key: &str, target_time: f64, was_playing: bool) {
        if !target_time.is_finite() || target_time < 0.5 || media_key.is_empty() {
            return;
        }
        let escaped_key = media_key
            .replace('\\', "\\\\")
            .replace('\'', "\\'")
            .replace(['\n', '\r'], "");
        let play_flag = if was_playing { "true" } else { "false" };
        let js = format!(
            r#"(function(){{
var expectedKey = '{escaped_key}';
var target = {target_time:.2};
var wantPlay = {play_flag};
var startHref = location.href;
var attempts = 0;
function tryRestore() {{
  try {{
    if (location.href !== startHref) return;
    attempts++;
    var v = document.querySelector('video');
    if (v && v.readyState >= 1) {{
      var curKey = (window.__kitbw_media_key ? window.__kitbw_media_key(v) : (v.currentSrc || location.pathname + location.search));
      if (curKey === expectedKey || expectedKey.indexOf('yt:') === 0 && curKey === expectedKey) {{
        v.currentTime = Math.min(target, (isFinite(v.duration) && v.duration > 1) ? v.duration - 0.25 : target);
        if (wantPlay) {{
          var p = v.play();
          if (p && typeof p.catch === 'function') p.catch(function(){{}});
        }} else {{
          v.pause();
        }}
        if (window.chrome && window.chrome.webview) {{
          window.chrome.webview.postMessage('KITBW_MEDIA_RESTORED:' + v.currentTime.toFixed(2) + ':' + (!v.paused ? '1' : '0') + ':' + location.href);
        }}
        return;
      }}
    }}
    if (attempts < 24) setTimeout(tryRestore, 250);
  }} catch (e) {{}}
}}
tryRestore();
}})();"#
        );
        self.execute_script_fire_and_forget(&js);
    }

    pub fn navigate(&self, url: &str) -> Result<(), String> {
        let wide = pwstr_from_str(url);
        unsafe {
            self.webview
                .Navigate(PCWSTR(wide.as_ptr()))
                .map_err(|e| format!("Failed to start navigation to {url}: {e}"))
        }
    }

    pub fn reload(&self) {
        unsafe {
            let _ = self.webview.Reload();
        }
    }

    #[allow(dead_code)]
    pub fn go_back(&self) {
        unsafe {
            let mut can = BOOL::default();
            if self.webview.CanGoBack(&mut can).is_ok() && can.as_bool() {
                let _ = self.webview.GoBack();
            }
        }
    }

    #[allow(dead_code)]
    pub fn go_forward(&self) {
        unsafe {
            let mut can = BOOL::default();
            if self.webview.CanGoForward(&mut can).is_ok() && can.as_bool() {
                let _ = self.webview.GoForward();
            }
        }
    }

    #[allow(dead_code)]
    pub fn history_flags(&self) -> (bool, bool) {
        unsafe {
            let mut back = BOOL::default();
            let mut fwd = BOOL::default();
            let _ = self.webview.CanGoBack(&mut back);
            let _ = self.webview.CanGoForward(&mut fwd);
            (back.as_bool(), fwd.as_bool())
        }
    }

    pub fn current_source_and_title(&self) -> (Option<String>, Option<String>) {
        unsafe {
            let mut src_pwstr = windows_core::PWSTR::null();
            let src = if self.webview.Source(&mut src_pwstr).is_ok() {
                let s = take_pwstr(src_pwstr);
                if s.is_empty() || s == "about:blank" {
                    None
                } else {
                    Some(s)
                }
            } else {
                None
            };

            let mut title_pwstr = windows_core::PWSTR::null();
            let title = if self.webview.DocumentTitle(&mut title_pwstr).is_ok() {
                let t = take_pwstr(title_pwstr);
                if t.is_empty() { None } else { Some(t) }
            } else {
                None
            };

            (src, title)
        }
    }

    pub fn supports_native_find(&self) -> bool {
        self.find_controller.is_some() && self.find_options.is_some()
    }

    pub fn start_find(&self, query: &str, find_seq: u64, sink: EventSink) -> Result<bool, String> {
        self.active_find_seq.set(find_seq);
        if query.is_empty() {
            self.stop_find();
            return Ok(self.supports_native_find());
        }
        let (Some(find), Some(opts)) = (&self.find_controller, &self.find_options) else {
            return Ok(false);
        };
        let wide = pwstr_from_str(query);
        unsafe {
            let _ = opts.SetSuppressDefaultFindDialog(true);
            let _ = opts.SetShouldHighlightAllMatches(true);
            let _ = opts.SetIsCaseSensitive(false);
            let _ = opts.SetShouldMatchWord(false);
            opts.SetFindTerm(PCWSTR(wide.as_ptr()))
                .map_err(|e| format!("SetFindTerm failed: {e}"))?;
        }
        let find_clone = find.clone();
        let tab_id = self.tab_id;
        let epoch = self.epoch;
        let seq_cell = Rc::clone(&self.active_find_seq);
        let handler: ICoreWebView2FindStartCompletedHandler =
            FindStartCompletedHandler::create(Box::new(move |error_code| {
                if error_code.is_ok() && seq_cell.get() == find_seq {
                    let (active_idx, count) = read_find_counts(&find_clone);
                    sink(WebViewEvent::FindMatchStateChanged {
                        tab_id,
                        epoch,
                        find_seq,
                        active_match_index: active_idx,
                        match_count: count,
                    });
                }
                Ok(())
            }));
        unsafe {
            find.Start(opts, &handler)
                .map_err(|e| format!("ICoreWebView2Find::Start failed: {e}"))?;
        }
        Ok(true)
    }

    pub fn find_next(&self) -> bool {
        if let Some(find) = &self.find_controller {
            unsafe { find.FindNext().is_ok() }
        } else {
            false
        }
    }

    pub fn find_previous(&self) -> bool {
        if let Some(find) = &self.find_controller {
            unsafe { find.FindPrevious().is_ok() }
        } else {
            false
        }
    }

    pub fn stop_find(&self) {
        self.active_find_seq
            .set(self.active_find_seq.get().wrapping_add(1));
        if let Some(find) = &self.find_controller {
            unsafe {
                let _ = find.Stop();
            }
        }
    }

    /// Unregisters all event handlers and closes the underlying WebView2 controller.
    pub fn close_and_unregister(self) {
        self.active_find_seq
            .set(self.active_find_seq.get().wrapping_add(1));
        unsafe {
            if let Some(find) = &self.find_controller {
                if let Some(tok) = self.find_active_match_token {
                    let _ = find.remove_ActiveMatchIndexChanged(tok);
                }
                if let Some(tok) = self.find_match_count_token {
                    let _ = find.remove_MatchCountChanged(tok);
                }
                let _ = find.Stop();
            }
            let _ = self
                .webview
                .remove_NavigationStarting(self.nav_starting_token);
            let _ = self.webview.remove_SourceChanged(self.source_changed_token);
            let _ = self
                .webview
                .remove_HistoryChanged(self.history_changed_token);
            let _ = self
                .webview
                .remove_DocumentTitleChanged(self.title_changed_token);
            let _ = self
                .webview
                .remove_NavigationCompleted(self.nav_completed_token);
            let _ = self
                .webview
                .remove_WebMessageReceived(self.web_message_token);
            let _ = self
                .webview
                .remove_NewWindowRequested(self.new_window_token);
            if let Some(dl_tok) = self.download_starting_token
                && let Ok(wv4) = self.webview.cast::<ICoreWebView2_4>()
            {
                let _ = wv4.remove_DownloadStarting(dl_tok);
            }
            if let Some(wr_tok) = self.web_resource_token {
                let _ = self.webview.remove_WebResourceRequested(wr_tok);
            }
            if let Ok(wv8) = self.webview.cast::<ICoreWebView2_8>() {
                if let Some(tok) = self.audio_playing_token {
                    let _ = wv8.remove_IsDocumentPlayingAudioChanged(tok);
                }
                if let Some(tok) = self.muted_changed_token {
                    let _ = wv8.remove_IsMutedChanged(tok);
                }
            }
            let _ = self.controller.SetIsVisible(false);
            let _ = self.controller.Close();
        }
    }
}

pub type EventSink = Rc<dyn Fn(WebViewEvent)>;

pub struct WebViewHost {
    environment: Option<ICoreWebView2Environment>,
    env_creating: bool,
    controller_creating_for: Option<(TabId, u64)>,
    live: Option<LiveController>,
    retained_controllers: HashMap<TabId, LiveController>,
    pending_target: Option<(TabId, u64, String)>,
    user_data_folder: String,
    simulate_unavailable: bool,
    reuse_environment: bool,
    scroll_restore_enabled: bool,
    early_nav_dispatch: bool,
    next_download_id: Rc<Cell<u64>>,
    active_downloads: Rc<RefCell<HashMap<u64, ICoreWebView2DownloadOperation>>>,
    permissions: Rc<std::cell::RefCell<crate::permissions::SitePermissionsStore>>,
    blocker: Rc<std::cell::RefCell<crate::blocker::BlockerEngine>>,
    active_page_url: Rc<std::cell::RefCell<Option<String>>>,
    ephemeral_clear_controller: Rc<std::cell::RefCell<Option<ICoreWebView2Controller>>>,
    anchor_controller: Rc<std::cell::RefCell<Option<ICoreWebView2Controller>>>,
    anchor_creating: Rc<Cell<bool>>,
    retiring_controller: Rc<std::cell::RefCell<Option<LiveController>>>,
    live_active_flag: Rc<Cell<bool>>,
    last_parent_hwnd: HWND,
    dns_additional_args: Option<String>,
    is_private: bool,
    split_live: Option<LiveController>,
    split_pending_url: Option<String>,
}

impl WebViewHost {
    pub fn new(
        user_data_folder: String,
        simulate_unavailable: bool,
        reuse_environment: bool,
        scroll_restore_enabled: bool,
        early_nav_dispatch: bool,
    ) -> Self {
        Self {
            environment: None,
            env_creating: false,
            controller_creating_for: None,
            live: None,
            retained_controllers: HashMap::new(),
            pending_target: None,
            user_data_folder,
            simulate_unavailable,
            reuse_environment,
            scroll_restore_enabled,
            early_nav_dispatch,
            next_download_id: Rc::new(Cell::new(1)),
            active_downloads: Rc::new(RefCell::new(HashMap::new())),
            permissions: Rc::new(std::cell::RefCell::new(
                crate::permissions::SitePermissionsStore::new_unloaded(),
            )),
            blocker: Rc::new(std::cell::RefCell::new(crate::blocker::BlockerEngine::new(
                false,
                &[],
            ))),
            active_page_url: Rc::new(std::cell::RefCell::new(None)),
            ephemeral_clear_controller: Rc::new(std::cell::RefCell::new(None)),
            anchor_controller: Rc::new(std::cell::RefCell::new(None)),
            anchor_creating: Rc::new(Cell::new(false)),
            retiring_controller: Rc::new(std::cell::RefCell::new(None)),
            live_active_flag: Rc::new(Cell::new(false)),
            last_parent_hwnd: HWND::default(),
            dns_additional_args: None,
            is_private: false,
            split_live: None,
            split_pending_url: None,
        }
    }

    pub fn set_is_private(&mut self, is_private: bool) {
        self.is_private = is_private;
    }

    pub fn close_ephemeral_clear_controller(&self) {
        if let Some(ctrl) = self.ephemeral_clear_controller.borrow_mut().take() {
            unsafe {
                let _ = ctrl.Close();
            }
        }
    }

    pub fn permissions_handle(
        &self,
    ) -> Rc<std::cell::RefCell<crate::permissions::SitePermissionsStore>> {
        Rc::clone(&self.permissions)
    }

    pub fn configure_blocker(&self, enabled: bool, exceptions: &[String]) {
        let mut b = self.blocker.borrow_mut();
        b.set_enabled(enabled);
        b.set_exceptions(exceptions);
    }

    pub fn set_active_page_url(&self, url: Option<String>) {
        *self.active_page_url.borrow_mut() = url;
    }

    pub fn has_environment(&self) -> bool {
        self.environment.is_some()
    }

    pub fn set_dns_browser_args(&mut self, additional_args: Option<String>) -> bool {
        if self.dns_additional_args == additional_args {
            return false;
        }
        self.dns_additional_args = additional_args;
        self.release_all_controllers_and_environment();
        true
    }

    pub fn release_all_controllers_and_environment(&mut self) {
        self.close_split_view();
        self.pending_target = None;
        self.controller_creating_for = None;
        self.live_active_flag.set(false);
        if let Some(live) = self.live.take() {
            live.close_and_unregister();
        }
        let retained: Vec<_> = self.retained_controllers.drain().map(|(_, v)| v).collect();
        for r in retained {
            r.close_and_unregister();
        }
        if let Some(ret) = self.retiring_controller.borrow_mut().take() {
            ret.close_and_unregister();
        }
        if let Some(anchor) = self.anchor_controller.borrow_mut().take() {
            unsafe {
                let _ = anchor.SetIsVisible(false);
                let _ = anchor.Close();
            }
        }
        self.anchor_creating.set(false);
        self.environment = None;
    }

    fn build_env_options(&self) -> Option<ICoreWebView2EnvironmentOptions> {
        let cache_arg = "--disk-cache-size=134217728";
        let combined = match self.dns_additional_args.as_deref() {
            Some(dns) if !dns.trim().is_empty() => format!("{dns} {cache_arg}"),
            _ => cache_arg.to_string(),
        };
        let opts = CoreWebView2EnvironmentOptions::default();
        unsafe {
            opts.set_additional_browser_arguments(combined);
        }
        Some(opts.into())
    }

    fn create_controller_for_hwnd(
        &self,
        env: &ICoreWebView2Environment,
        hwnd: HWND,
        handler: &ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
    ) -> windows_core::Result<()> {
        create_controller_with_privacy(self.is_private, env, hwnd, handler)
    }

    pub fn scroll_restore_enabled(&self) -> bool {
        self.scroll_restore_enabled
    }

    pub fn reuse_environment(&self) -> bool {
        self.reuse_environment
    }

    pub fn has_live_controller_for(&self, tab_id: TabId, epoch: u64) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.tab_id == tab_id && live.epoch == epoch)
    }

    pub fn live_controller(&self) -> Option<&LiveController> {
        self.live.as_ref()
    }

    /// Snapshots the active controller's latest URL & title, unregisters handlers, and closes it.
    /// If `release_environment_if_idle` is true, also drops the environment reference so that
    /// all WebView2 references are released when the final live page closes.
    pub fn close_active_controller(
        &mut self,
        release_environment: bool,
    ) -> Option<(TabId, Option<String>, Option<String>)> {
        self.pending_target = None;
        self.controller_creating_for = None;
        self.live_active_flag.set(false);
        let snapshot = if let Some(live) = self.live.take() {
            let tab_id = live.tab_id;
            let (src, title) = live.current_source_and_title();
            if !release_environment
                && self.reuse_environment
                && self.retained_controllers.is_empty()
                && let Some(env) = self.environment.clone()
                && !self.last_parent_hwnd.is_invalid()
            {
                live.set_visible(false);
                if let Some(old_ret) = self.retiring_controller.borrow_mut().replace(live) {
                    old_ret.close_and_unregister();
                }
                self.ensure_session_anchor_controller(self.last_parent_hwnd, &env);
            } else {
                live.close_and_unregister();
            }
            Some((tab_id, src, title))
        } else {
            None
        };

        if release_environment && self.retained_controllers.is_empty() && !self.env_creating {
            if let Some(ret) = self.retiring_controller.borrow_mut().take() {
                ret.close_and_unregister();
            }
            if let Some(anchor) = self.anchor_controller.borrow_mut().take() {
                unsafe {
                    let _ = anchor.SetIsVisible(false);
                    let _ = anchor.Close();
                }
            }
            self.anchor_creating.set(false);
            self.environment = None;
        }
        snapshot
    }

    pub fn park_or_retain_active_controller(
        &mut self,
        keep_awake: bool,
        release_environment: bool,
    ) -> Option<(TabId, Option<String>, Option<String>)> {
        if keep_awake && let Some(live) = self.live.take() {
            self.pending_target = None;
            self.controller_creating_for = None;
            self.live_active_flag.set(false);
            let tab_id = live.tab_id;
            let (src, title) = live.current_source_and_title();
            live.set_visible(false);
            if let Some(old) = self.retained_controllers.insert(tab_id, live) {
                old.close_and_unregister();
            }
            return Some((tab_id, src, title));
        }
        self.close_active_controller(release_environment)
    }

    pub fn has_retained_controller(&self, tab_id: TabId) -> bool {
        self.retained_controllers.contains_key(&tab_id)
    }

    pub fn retained_controller_count(&self) -> usize {
        self.retained_controllers.len()
    }

    pub fn activate_retained_controller(
        &mut self,
        tab_id: TabId,
        new_epoch: u64,
        bounds: RECT,
    ) -> bool {
        let Some(mut ctrl) = self.retained_controllers.remove(&tab_id) else {
            return false;
        };
        if let Some(prev) = self.live.take() {
            prev.close_and_unregister();
        }
        ctrl.set_epoch(new_epoch);
        ctrl.set_bounds_with_visibility(bounds, true);
        self.live = Some(ctrl);
        self.live_active_flag.set(true);
        true
    }

    pub fn set_tab_muted(&self, tab_id: TabId, muted: bool) -> bool {
        if let Some(live) = self.live.as_ref()
            && live.tab_id == tab_id
        {
            return live.set_muted(muted);
        }
        if let Some(retained) = self.retained_controllers.get(&tab_id) {
            return retained.set_muted(muted);
        }
        false
    }

    pub fn toggle_active_reader_mode(&self) -> bool {
        if let Some(live) = self.live.as_ref() {
            live.toggle_reader_mode();
            return true;
        }
        false
    }

    pub fn capture_active_screenshot(&self, path: std::path::PathBuf, sink: EventSink) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.capture_preview_to_png(path, sink);
        }
        false
    }

    pub fn save_active_page_as_html(&self, path: std::path::PathBuf, sink: EventSink) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.save_page_as_html(path, sink);
        }
        false
    }

    pub fn open_active_devtools(&self) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.open_devtools();
        }
        false
    }

    pub fn toggle_active_picture_in_picture(&self) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.toggle_picture_in_picture();
        }
        false
    }

    pub fn toggle_tab_media_playback(&self, tab_id: TabId) -> bool {
        if let Some(live) = self.live.as_ref()
            && live.tab_id == tab_id
        {
            return live.toggle_media_playback();
        }
        if let Some((_, ret)) = self
            .retained_controllers
            .iter()
            .find(|(_, r)| r.tab_id == tab_id)
        {
            return ret.toggle_media_playback();
        }
        false
    }

    pub fn capture_active_screenshot_to_clipboard(&self, sink: &EventSink) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.capture_preview_to_clipboard(sink);
        }
        false
    }

    pub fn execute_script_on_active(&self, js: &str) -> bool {
        if let Some(live) = self.live.as_ref() {
            return live.execute_script(js);
        }
        false
    }

    pub fn open_split_view(
        &mut self,
        hwnd: HWND,
        url: String,
        sink: EventSink,
    ) -> Result<(), String> {
        self.close_split_view();
        let Some(env) = self.environment.clone() else {
            return Err("Open a web page first to use Split View.".to_string());
        };
        self.split_pending_url = Some(url);
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |error_code, controller| {
                let result = match (error_code, controller) {
                    (Ok(()), Some(ctrl)) => Ok(ctrl),
                    (Err(e), _) => Err(format!("Split View controller failed: {e}")),
                    (Ok(()), None) => Err("Split View returned null controller.".to_string()),
                };
                sink(WebViewEvent::SplitControllerCreated { result });
                Ok(())
            },
        ));
        self.create_controller_for_hwnd(&env, hwnd, &handler)
            .map_err(|e| format!("Split View CreateCoreWebView2Controller failed: {e}"))
    }

    pub fn attach_split_controller(
        &mut self,
        bounds: RECT,
        controller: ICoreWebView2Controller,
        sink: &EventSink,
    ) -> Result<(), String> {
        let webview = unsafe {
            controller
                .CoreWebView2()
                .map_err(|e| format!("Split View CoreWebView2 failed: {e}"))?
        };
        let sink_sc = Rc::clone(sink);
        let sc_handler: ICoreWebView2SourceChangedEventHandler =
            SourceChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(wv) = sender {
                    let (uri, title) = read_webview_state(&wv);
                    sink_sc(WebViewEvent::SplitStateChanged { uri, title });
                }
                Ok(())
            }));
        let mut sc_tok = 0i64;
        let _ = unsafe { webview.add_SourceChanged(&sc_handler, &mut sc_tok) };

        let sink_tc = Rc::clone(sink);
        let tc_handler: ICoreWebView2DocumentTitleChangedEventHandler =
            DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
                if let Some(wv) = sender {
                    let (uri, title) = read_webview_state(&wv);
                    sink_tc(WebViewEvent::SplitStateChanged { uri, title });
                }
                Ok(())
            }));
        let mut tc_tok = 0i64;
        let _ = unsafe { webview.add_DocumentTitleChanged(&tc_handler, &mut tc_tok) };

        let shared_epoch = Rc::new(Cell::new(0));
        let nav_starting_token =
            register_nav_starting(&webview, 0, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let history_changed_token =
            register_history_changed(&webview, 0, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let nav_completed_token =
            register_nav_completed(&webview, 0, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let web_message_token =
            register_web_message_received(&webview, 0, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let new_window_token =
            register_new_window_requested(&webview, 0, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let web_resource_token = register_web_resource_requested(
            &webview,
            self.environment.as_ref(),
            0,
            Rc::clone(&shared_epoch),
            Rc::clone(&self.blocker),
            Rc::clone(&self.active_page_url),
            Rc::clone(sink),
        );

        let live = LiveController {
            tab_id: 0,
            epoch: 0,
            shared_epoch,
            controller,
            webview,
            nav_starting_token,
            source_changed_token: sc_tok,
            history_changed_token,
            title_changed_token: tc_tok,
            nav_completed_token,
            web_message_token,
            new_window_token,
            download_starting_token: None,
            web_resource_token,
            audio_playing_token: None,
            muted_changed_token: None,
            find_controller: None,
            find_options: None,
            find_active_match_token: None,
            find_match_count_token: None,
            active_find_seq: Rc::new(Cell::new(0)),
        };
        live.set_bounds_with_visibility(bounds, true);
        if let Some(url) = self.split_pending_url.take() {
            let _ = live.navigate(&url);
        }
        self.split_live = Some(live);
        Ok(())
    }

    pub fn set_split_bounds(&self, bounds: RECT, visible: bool) {
        if let Some(ref split) = self.split_live {
            split.set_bounds_with_visibility(bounds, visible);
        }
    }

    pub fn close_split_view(&mut self) {
        self.split_pending_url = None;
        if let Some(split) = self.split_live.take() {
            split.close_and_unregister();
        }
    }

    pub fn park_retained_tab(
        &mut self,
        tab_id: TabId,
        release_environment_if_idle: bool,
    ) -> Option<(Option<String>, Option<String>)> {
        let ctrl = self.retained_controllers.remove(&tab_id)?;
        let snapshot = ctrl.current_source_and_title();
        if !release_environment_if_idle
            && self.reuse_environment
            && self.live.is_none()
            && self.retained_controllers.is_empty()
            && let Some(env) = self.environment.clone()
            && !self.last_parent_hwnd.is_invalid()
        {
            ctrl.set_visible(false);
            if let Some(old_ret) = self.retiring_controller.borrow_mut().replace(ctrl) {
                old_ret.close_and_unregister();
            }
            self.ensure_session_anchor_controller(self.last_parent_hwnd, &env);
        } else {
            ctrl.close_and_unregister();
        }
        if release_environment_if_idle
            && self.live.is_none()
            && self.retained_controllers.is_empty()
            && !self.env_creating
        {
            if let Some(ret) = self.retiring_controller.borrow_mut().take() {
                ret.close_and_unregister();
            }
            if let Some(anchor) = self.anchor_controller.borrow_mut().take() {
                unsafe {
                    let _ = anchor.SetIsVisible(false);
                    let _ = anchor.Close();
                }
            }
            self.anchor_creating.set(false);
            self.environment = None;
        }
        Some(snapshot)
    }

    pub fn close_all_retained_controllers(&mut self) {
        for (_, ctrl) in self.retained_controllers.drain() {
            ctrl.close_and_unregister();
        }
    }

    pub fn pause_download(&self, download_id: u64) -> Result<(), String> {
        let guard = self.active_downloads.borrow();
        let Some(op) = guard.get(&download_id) else {
            return Err("Download operation is no longer active.".to_string());
        };
        unsafe { op.Pause().map_err(|e| format!("Pause failed: {e}")) }
    }

    pub fn resume_download(&self, download_id: u64) -> Result<bool, String> {
        let guard = self.active_downloads.borrow();
        let Some(op) = guard.get(&download_id) else {
            return Err("Download operation is no longer available.".to_string());
        };
        unsafe {
            let mut can_resume = windows_core::BOOL(0);
            if op.CanResume(&mut can_resume).is_err() || !can_resume.as_bool() {
                return Ok(false);
            }
            op.Resume().map_err(|e| format!("Resume failed: {e}"))?;
            Ok(true)
        }
    }

    pub fn remove_download_operation(&self, download_id: u64) {
        self.active_downloads.borrow_mut().remove(&download_id);
    }

    fn ensure_session_anchor_controller(&self, hwnd: HWND, env: &ICoreWebView2Environment) {
        if !self.reuse_environment || self.anchor_creating.get() {
            return;
        }
        if self.anchor_controller.borrow().is_some() {
            if let Some(ret) = self.retiring_controller.borrow_mut().take() {
                ret.close_and_unregister();
            }
            return;
        }
        self.anchor_creating.set(true);
        let slot = Rc::clone(&self.anchor_controller);
        let creating = Rc::clone(&self.anchor_creating);
        let retiring = Rc::clone(&self.retiring_controller);
        let live_flag = Rc::clone(&self.live_active_flag);
        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |res, controller| {
                creating.set(false);
                if let (Ok(()), Some(ctrl)) = (res, controller) {
                    if live_flag.get() {
                        unsafe {
                            let _ = ctrl.SetIsVisible(false);
                            let _ = ctrl.Close();
                        }
                    } else {
                        unsafe {
                            let _ = ctrl.SetIsVisible(false);
                            let _ = ctrl.SetBounds(RECT {
                                left: 0,
                                top: 0,
                                right: 0,
                                bottom: 0,
                            });
                        }
                        if let Some(old) = slot.borrow_mut().replace(ctrl) {
                            unsafe {
                                let _ = old.Close();
                            }
                        }
                    }
                }
                if let Some(ret) = retiring.borrow_mut().take() {
                    ret.close_and_unregister();
                }
                Ok(())
            },
        ));
        if self
            .create_controller_for_hwnd(env, hwnd, &handler)
            .is_err()
        {
            self.anchor_creating.set(false);
            if let Some(ret) = self.retiring_controller.borrow_mut().take() {
                ret.close_and_unregister();
            }
        }
    }

    pub fn resize_with_visibility(&self, bounds: RECT, visible: bool) {
        if let Some(live) = &self.live {
            live.set_bounds_with_visibility(bounds, visible);
        }
    }

    pub fn set_live_visible(&self, visible: bool) {
        if let Some(live) = &self.live {
            live.set_visible(visible);
        }
    }

    /// Requests navigation for `(tab_id, epoch)` to `url`.
    /// Lazily initializes the WebView2 environment and single controller on first navigation.
    #[allow(clippy::too_many_arguments)]
    pub fn navigate_or_create(
        &mut self,
        hwnd: HWND,
        bounds: RECT,
        tab_id: TabId,
        epoch: u64,
        url: String,
        sink: EventSink,
        telemetry: &TelemetryLogger,
    ) -> Result<(), String> {
        if self.simulate_unavailable {
            return Err(
                "Microsoft Edge WebView2 Runtime is unavailable (simulated via --simulate-no-webview2). \
                 Install the Evergreen WebView2 Runtime from https://developer.microsoft.com/microsoft-edge/webview2/ \
                 and reload this tab."
                    .to_string(),
            );
        }

        if let Some(live) = &self.live
            && live.tab_id == tab_id
            && live.epoch == epoch
        {
            live.set_bounds(bounds);
            live.navigate(&url)?;
            telemetry.log_event(
                "navigation_dispatched",
                &format!(
                    "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\",\"nav_dispatched_elapsed_ms\":{:.3}",
                    url.replace('"', "\\\""),
                    telemetry.nav_elapsed_ms()
                ),
            );
            return Ok(());
        }

        // Keep previous live controller hidden in `retiring_controller` until replacement finishes creating,
        // so msedgewebview2.exe never drops to 0 controllers during tab switches or same-tab navigations.
        self.last_parent_hwnd = hwnd;
        if let Some(prev) = self.live.take() {
            prev.set_visible(false);
            if self.reuse_environment {
                if let Some(old_ret) = self.retiring_controller.borrow_mut().replace(prev) {
                    old_ret.close_and_unregister();
                }
            } else {
                prev.close_and_unregister();
            }
        }
        if !self.reuse_environment {
            self.environment = None;
        }

        self.pending_target = Some((tab_id, epoch, url));

        if let Some(env) = self.environment.clone() {
            self.begin_create_controller(hwnd, &env, tab_id, epoch, &sink, telemetry)?;
            return Ok(());
        }

        if self.env_creating {
            return Ok(());
        }

        self.env_creating = true;
        let udf_wide = pwstr_from_str(&self.user_data_folder);
        let sink_clone = Rc::clone(&sink);

        telemetry.log_event(
            "env_create_requested",
            &format!(
                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"env_req_elapsed_ms\":{:.3}",
                telemetry.nav_elapsed_ms()
            ),
        );

        let handler = CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(
            move |error_code, environment| {
                let res = match (error_code, environment) {
                    (Ok(()), Some(env)) => Ok(env),
                    (Err(e), _) => Err(format!(
                        "WebView2 Runtime initialization failed ({e}). Ensure Microsoft Edge WebView2 Evergreen Runtime is installed."
                    )),
                    (Ok(()), None) => Err(
                        "WebView2 Runtime returned a null environment. Install or repair the Microsoft Edge WebView2 Evergreen Runtime."
                            .to_string(),
                    ),
                };
                sink_clone(WebViewEvent::EnvironmentCreated { result: res });
                Ok(())
            },
        ));

        let env_opts = self.build_env_options();
        let hr = unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(udf_wide.as_ptr()),
                env_opts.as_ref(),
                &handler,
            )
        };

        if let Err(e) = hr {
            self.env_creating = false;
            self.pending_target = None;
            return Err(format!(
                "Microsoft Edge WebView2 Runtime could not be loaded ({e}). Install the WebView2 Evergreen Runtime to browse web pages."
            ));
        }

        Ok(())
    }

    pub fn on_environment_created(
        &mut self,
        hwnd: HWND,
        result: Result<ICoreWebView2Environment, String>,
        sink: EventSink,
        telemetry: &TelemetryLogger,
    ) -> Result<(), (Option<TabId>, String)> {
        self.env_creating = false;
        let is_ok = result.is_ok();
        let (pending_tid, pending_ep) = self
            .pending_target
            .as_ref()
            .map(|(t, e, _)| (*t, *e))
            .unwrap_or((0, 0));
        telemetry.log_event(
            "env_create_completed",
            &format!(
                "\"tab_id\":{pending_tid},\"epoch\":{pending_ep},\"is_success\":{is_ok},\"env_created_elapsed_ms\":{:.3}",
                telemetry.nav_elapsed_ms()
            ),
        );
        let env = match result {
            Ok(env) => env,
            Err(err) => {
                let target_tab = self.pending_target.take().map(|(tid, _, _)| tid);
                return Err((target_tab, err));
            }
        };

        // If all live pages were closed while environment creation was in flight, drop it immediately.
        let Some((tab_id, epoch, _)) = self.pending_target.clone() else {
            self.environment = None;
            return Ok(());
        };
        self.last_parent_hwnd = hwnd;

        self.environment = Some(env.clone());
        if let Err(err) = self.begin_create_controller(hwnd, &env, tab_id, epoch, &sink, telemetry)
        {
            self.pending_target = None;
            return Err((Some(tab_id), err));
        }
        Ok(())
    }

    fn begin_create_controller(
        &mut self,
        hwnd: HWND,
        env: &ICoreWebView2Environment,
        tab_id: TabId,
        epoch: u64,
        sink: &EventSink,
        telemetry: &TelemetryLogger,
    ) -> Result<(), String> {
        if self.controller_creating_for == Some((tab_id, epoch)) {
            return Ok(());
        }
        self.controller_creating_for = Some((tab_id, epoch));
        let sink_clone = Rc::clone(sink);

        telemetry.log_event(
            "controller_create_requested",
            &format!(
                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"ctrl_req_elapsed_ms\":{:.3}",
                telemetry.nav_elapsed_ms()
            ),
        );

        let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
            move |error_code, controller| {
                let result = match (error_code, controller) {
                    (Ok(()), Some(ctrl)) => Ok(ctrl),
                    (Err(e), _) => Err(format!("Failed to create WebView2 controller: {e}")),
                    (Ok(()), None) => {
                        Err("WebView2 returned a null controller instance.".to_string())
                    }
                };
                sink_clone(WebViewEvent::ControllerCreated {
                    tab_id,
                    epoch,
                    result,
                });
                Ok(())
            },
        ));

        self.create_controller_for_hwnd(env, hwnd, &handler)
            .map_err(|e| format!("CreateCoreWebView2Controller call failed: {e}"))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn attach_created_controller(
        &mut self,
        tab_id: TabId,
        epoch: u64,
        active_tab_id: TabId,
        active_epoch: u64,
        bounds: RECT,
        controller: ICoreWebView2Controller,
        sink: &EventSink,
        telemetry: &TelemetryLogger,
    ) -> Result<bool, String> {
        if self.controller_creating_for == Some((tab_id, epoch)) {
            self.controller_creating_for = None;
        }

        telemetry.log_event(
            "controller_create_completed",
            &format!(
                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"is_active\":{},\"ctrl_created_elapsed_ms\":{:.3}",
                tab_id == active_tab_id && epoch == active_epoch,
                telemetry.nav_elapsed_ms()
            ),
        );

        // Guard against stale async callback if the user switched or closed the tab while creating.
        if tab_id != active_tab_id || epoch != active_epoch {
            unsafe {
                let _ = controller.SetIsVisible(false);
                let _ = controller.Close();
            }
            if self.live.is_none() && self.pending_target.is_none() && !self.reuse_environment {
                self.environment = None;
            }
            return Ok(false);
        }

        // Ensure at most 1 live controller exists and drop any anchor/retiring controller now that live is ready.
        self.live_active_flag.set(true);
        if let Some(prev) = self.live.take() {
            prev.close_and_unregister();
        }
        if let Some(ret) = self.retiring_controller.borrow_mut().take() {
            ret.close_and_unregister();
        }
        if let Some(anchor) = self.anchor_controller.borrow_mut().take() {
            unsafe {
                let _ = anchor.SetIsVisible(false);
                let _ = anchor.Close();
            }
        }

        let webview = unsafe {
            controller
                .CoreWebView2()
                .map_err(|e| format!("Failed to obtain CoreWebView2 interface: {e}"))?
        };

        let shared_epoch = Rc::new(Cell::new(epoch));

        // Preserve default security settings: we do not weaken web security, script/XSS filters, or sandbox defaults.
        if self.early_nav_dispatch {
            let nav_starting_token =
                register_nav_starting(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
            let nav_completed_token = register_nav_completed(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let web_message_token = register_web_message_received(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let new_window_token = register_new_window_requested(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let _fs_token = register_fullscreen_element_changed(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                sink,
            );
            let _perm_token = register_permission_requested(
                &webview,
                HWND::default(),
                Rc::clone(&self.permissions),
                Rc::clone(sink),
            );
            let download_starting_token = register_download_starting(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(&self.next_download_id),
                Rc::clone(&self.active_downloads),
                Rc::clone(sink),
            );
            let web_resource_token = register_web_resource_requested(
                &webview,
                self.environment.as_ref(),
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(&self.blocker),
                Rc::clone(&self.active_page_url),
                Rc::clone(sink),
            );

            if self.scroll_restore_enabled {
                let script_wide = pwstr_from_str(TOP_LEVEL_SCROLL_TRACKER_SCRIPT);
                let script_handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                    Box::new(|_err, _id| Ok(())),
                );
                unsafe {
                    let _ = webview.AddScriptToExecuteOnDocumentCreated(
                        PCWSTR(script_wide.as_ptr()),
                        &script_handler,
                    );
                }
            }

            // Candidate optimization: dispatch asynchronous Navigate(url) IPC to the WebView2 browser process
            // before synchronous SetBounds/SetIsVisible HWND composition and secondary UI handler registration.
            let mut early_nav_err: Option<String> = None;
            if let Some((pending_tab, pending_epoch, url)) = self.pending_target.take()
                && pending_tab == tab_id
                && pending_epoch == epoch
            {
                let wide = pwstr_from_str(&url);
                let nav_res = unsafe {
                    webview
                        .Navigate(PCWSTR(wide.as_ptr()))
                        .map_err(|e| format!("Failed to start navigation to {url}: {e}"))
                };
                match nav_res {
                    Ok(()) => {
                        telemetry.log_event(
                            "navigation_dispatched",
                            &format!(
                                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\",\"early_dispatch\":true,\"nav_dispatched_elapsed_ms\":{:.3}",
                                url.replace('"', "\\\""),
                                telemetry.nav_elapsed_ms()
                            ),
                        );
                    }
                    Err(e) => {
                        early_nav_err = Some(e);
                    }
                }
            }

            let source_changed_token = register_source_changed(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let history_changed_token = register_history_changed(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let title_changed_token = register_title_changed(
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                Rc::clone(sink),
            )?;
            let (audio_playing_token, muted_changed_token) =
                register_audio_handlers(&webview, tab_id, Rc::clone(&shared_epoch), sink);

            let active_find_seq = Rc::new(Cell::new(0u64));
            let (find_controller, find_options, find_active_match_token, find_match_count_token) =
                init_native_find(
                    self.environment.as_ref(),
                    &webview,
                    tab_id,
                    Rc::clone(&shared_epoch),
                    &active_find_seq,
                    sink,
                );

            let live = LiveController {
                tab_id,
                epoch,
                shared_epoch,
                controller,
                webview,
                nav_starting_token,
                source_changed_token,
                history_changed_token,
                title_changed_token,
                nav_completed_token,
                web_message_token,
                new_window_token,
                download_starting_token,
                web_resource_token,
                audio_playing_token,
                muted_changed_token,
                find_controller,
                find_options,
                find_active_match_token,
                find_match_count_token,
                active_find_seq,
            };

            live.set_bounds(bounds);
            self.live = Some(live);
            if let Some(err) = early_nav_err {
                return Err(err);
            }
            return Ok(true);
        }

        let nav_starting_token =
            register_nav_starting(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let source_changed_token =
            register_source_changed(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let history_changed_token =
            register_history_changed(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let title_changed_token =
            register_title_changed(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let (audio_playing_token, muted_changed_token) =
            register_audio_handlers(&webview, tab_id, Rc::clone(&shared_epoch), sink);
        let nav_completed_token =
            register_nav_completed(&webview, tab_id, Rc::clone(&shared_epoch), Rc::clone(sink))?;
        let web_message_token = register_web_message_received(
            &webview,
            tab_id,
            Rc::clone(&shared_epoch),
            Rc::clone(sink),
        )?;
        let new_window_token = register_new_window_requested(
            &webview,
            tab_id,
            Rc::clone(&shared_epoch),
            Rc::clone(sink),
        )?;
        let _fs_token =
            register_fullscreen_element_changed(&webview, tab_id, Rc::clone(&shared_epoch), sink);
        let _perm_token = register_permission_requested(
            &webview,
            HWND::default(),
            Rc::clone(&self.permissions),
            Rc::clone(sink),
        );
        let download_starting_token = register_download_starting(
            &webview,
            tab_id,
            Rc::clone(&shared_epoch),
            Rc::clone(&self.next_download_id),
            Rc::clone(&self.active_downloads),
            Rc::clone(sink),
        );
        let web_resource_token = register_web_resource_requested(
            &webview,
            self.environment.as_ref(),
            tab_id,
            Rc::clone(&shared_epoch),
            Rc::clone(&self.blocker),
            Rc::clone(&self.active_page_url),
            Rc::clone(sink),
        );

        if self.scroll_restore_enabled {
            let script_wide = pwstr_from_str(TOP_LEVEL_SCROLL_TRACKER_SCRIPT);
            let script_handler = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(
                Box::new(|_err, _id| Ok(())),
            );
            unsafe {
                let _ = webview.AddScriptToExecuteOnDocumentCreated(
                    PCWSTR(script_wide.as_ptr()),
                    &script_handler,
                );
            }
        }

        let active_find_seq = Rc::new(Cell::new(0u64));
        let (find_controller, find_options, find_active_match_token, find_match_count_token) =
            init_native_find(
                self.environment.as_ref(),
                &webview,
                tab_id,
                Rc::clone(&shared_epoch),
                &active_find_seq,
                sink,
            );

        let live = LiveController {
            tab_id,
            epoch,
            shared_epoch,
            controller,
            webview,
            nav_starting_token,
            source_changed_token,
            history_changed_token,
            title_changed_token,
            nav_completed_token,
            web_message_token,
            new_window_token,
            download_starting_token,
            web_resource_token,
            audio_playing_token,
            muted_changed_token,
            find_controller,
            find_options,
            find_active_match_token,
            find_match_count_token,
            active_find_seq,
        };

        live.set_bounds(bounds);

        if let Some((pending_tab, pending_epoch, url)) = self.pending_target.take()
            && pending_tab == tab_id
            && pending_epoch == epoch
        {
            live.navigate(&url)?;
            telemetry.log_event(
                "navigation_dispatched",
                &format!(
                    "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\",\"early_dispatch\":false,\"nav_dispatched_elapsed_ms\":{:.3}",
                    url.replace('"', "\\\""),
                    telemetry.nav_elapsed_ms()
                ),
            );
        }

        self.live = Some(live);
        Ok(true)
    }
}

fn read_find_counts(find: &ICoreWebView2Find) -> (i32, i32) {
    unsafe {
        let mut active_idx = -1i32;
        let mut count = 0i32;
        let _ = find.ActiveMatchIndex(&mut active_idx);
        let _ = find.MatchCount(&mut count);
        (active_idx, count)
    }
}

fn init_native_find(
    env: Option<&ICoreWebView2Environment>,
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    active_find_seq: &Rc<Cell<u64>>,
    sink: &EventSink,
) -> (
    Option<ICoreWebView2Find>,
    Option<ICoreWebView2FindOptions>,
    Option<i64>,
    Option<i64>,
) {
    let Ok(wv28) = webview.cast::<ICoreWebView2_28>() else {
        return (None, None, None, None);
    };
    let Ok(find) = (unsafe { wv28.Find() }) else {
        return (None, None, None, None);
    };
    let Some(env15) = env.and_then(|e| e.cast::<ICoreWebView2Environment15>().ok()) else {
        return (None, None, None, None);
    };
    let Ok(opts) = (unsafe { env15.CreateFindOptions() }) else {
        return (None, None, None, None);
    };

    unsafe {
        let _ = opts.SetSuppressDefaultFindDialog(true);
        let _ = opts.SetShouldHighlightAllMatches(true);
        let _ = opts.SetIsCaseSensitive(false);
        let _ = opts.SetShouldMatchWord(false);
    }

    let sink_active = Rc::clone(sink);
    let seq_active = Rc::clone(active_find_seq);
    let epoch_active = Rc::clone(&epoch);
    let active_handler: ICoreWebView2FindActiveMatchIndexChangedEventHandler =
        FindActiveMatchIndexChangedEventHandler::create(Box::new(move |sender, _args| {
            let find_seq = seq_active.get();
            if find_seq > 0
                && let Some(f) = sender
            {
                let (active_idx, count) = read_find_counts(&f);
                sink_active(WebViewEvent::FindMatchStateChanged {
                    tab_id,
                    epoch: epoch_active.get(),
                    find_seq,
                    active_match_index: active_idx,
                    match_count: count,
                });
            }
            Ok(())
        }));

    let mut active_token = 0i64;
    let active_tok_opt = unsafe {
        find.add_ActiveMatchIndexChanged(&active_handler, &mut active_token)
            .ok()
            .map(|()| active_token)
    };

    let sink_count = Rc::clone(sink);
    let seq_count = Rc::clone(active_find_seq);
    let epoch_count = epoch;
    let count_handler: ICoreWebView2FindMatchCountChangedEventHandler =
        FindMatchCountChangedEventHandler::create(Box::new(move |sender, _args| {
            let find_seq = seq_count.get();
            if find_seq > 0
                && let Some(f) = sender
            {
                let (active_idx, count) = read_find_counts(&f);
                sink_count(WebViewEvent::FindMatchStateChanged {
                    tab_id,
                    epoch: epoch_count.get(),
                    find_seq,
                    active_match_index: active_idx,
                    match_count: count,
                });
            }
            Ok(())
        }));

    let mut count_token = 0i64;
    let count_tok_opt = unsafe {
        find.add_MatchCountChanged(&count_handler, &mut count_token)
            .ok()
            .map(|()| count_token)
    };

    (Some(find), Some(opts), active_tok_opt, count_tok_opt)
}

fn read_webview_state(webview: &ICoreWebView2) -> (String, String) {
    unsafe {
        let mut src_pwstr = windows_core::PWSTR::null();
        let uri = if webview.Source(&mut src_pwstr).is_ok() {
            take_pwstr(src_pwstr)
        } else {
            String::new()
        };

        let mut title_pwstr = windows_core::PWSTR::null();
        let title = if webview.DocumentTitle(&mut title_pwstr).is_ok() {
            take_pwstr(title_pwstr)
        } else {
            String::new()
        };

        (uri, title)
    }
}

fn register_fullscreen_element_changed(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: &EventSink,
) -> Option<i64> {
    use webview2_com::ContainsFullScreenElementChangedEventHandler;
    let sink = Rc::clone(sink);
    let handler =
        ContainsFullScreenElementChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                let mut is_fs = BOOL::from(false);
                if unsafe { wv.ContainsFullScreenElement(&mut is_fs) }.is_ok() {
                    sink(WebViewEvent::FullScreenElementChanged {
                        tab_id,
                        epoch: epoch.get(),
                        is_fullscreen: is_fs.as_bool(),
                    });
                }
            }
            Ok(())
        }));
    let mut token = 0i64;
    if unsafe {
        webview
            .add_ContainsFullScreenElementChanged(&handler, &mut token)
            .is_ok()
    } {
        Some(token)
    } else {
        None
    }
}

fn register_nav_starting(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2NavigationStartingEventHandler =
        NavigationStartingEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2NavigationStartingEventArgs>| {
                if let Some(args) = args {
                    let mut pwstr = windows_core::PWSTR::null();
                    let mut nav_id = 0u64;
                    let uri = unsafe {
                        let _ = args.NavigationId(&mut nav_id);
                        if args.Uri(&mut pwstr).is_ok() {
                            take_pwstr(pwstr)
                        } else {
                            String::new()
                        }
                    };
                    if !uri.is_empty() && uri != "about:blank" {
                        sink(WebViewEvent::NavigationStarting {
                            tab_id,
                            epoch: epoch.get(),
                            navigation_id: nav_id,
                            uri,
                        });
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        webview
            .add_NavigationStarting(&handler, &mut token)
            .map_err(|e| format!("add_NavigationStarting failed: {e}"))?;
    }
    Ok(token)
}

fn register_source_changed(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2SourceChangedEventHandler =
        SourceChangedEventHandler::create(Box::new(
            move |sender, args: Option<ICoreWebView2SourceChangedEventArgs>| {
                if let Some(wv) = sender {
                    let mut is_new_doc = BOOL::from(true);
                    if let Some(a) = args {
                        unsafe {
                            let _ = a.IsNewDocument(&mut is_new_doc);
                        }
                    }
                    let (uri, _) = read_webview_state(&wv);
                    if !uri.is_empty() && uri != "about:blank" {
                        sink(WebViewEvent::SourceChanged {
                            tab_id,
                            epoch: epoch.get(),
                            uri,
                            is_new_document: is_new_doc.as_bool(),
                        });
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        webview
            .add_SourceChanged(&handler, &mut token)
            .map_err(|e| format!("add_SourceChanged failed: {e}"))?;
    }
    Ok(token)
}

fn register_history_changed(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2HistoryChangedEventHandler =
        HistoryChangedEventHandler::create(Box::new(move |_sender, _args| {
            sink(WebViewEvent::HistoryChanged {
                tab_id,
                epoch: epoch.get(),
            });
            Ok(())
        }));
    let mut token = 0i64;
    unsafe {
        webview
            .add_HistoryChanged(&handler, &mut token)
            .map_err(|e| format!("add_HistoryChanged failed: {e}"))?;
    }
    Ok(token)
}

fn register_title_changed(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2DocumentTitleChangedEventHandler =
        DocumentTitleChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender {
                let (_, title) = read_webview_state(&wv);
                if !title.is_empty() {
                    sink(WebViewEvent::DocumentTitleChanged {
                        tab_id,
                        epoch: epoch.get(),
                        title,
                    });
                }
            }
            Ok(())
        }));
    let mut token = 0i64;
    unsafe {
        webview
            .add_DocumentTitleChanged(&handler, &mut token)
            .map_err(|e| format!("add_DocumentTitleChanged failed: {e}"))?;
    }
    Ok(token)
}

fn decode_json_string_literal(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() >= 2 && trimmed.starts_with('"') && trimmed.ends_with('"') {
        let inner = &trimmed[1..trimmed.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some('/') => out.push('/'),
                    Some('u') => {
                        let hex: String = chars.by_ref().take(4).collect();
                        if let Ok(code) = u32::from_str_radix(&hex, 16)
                            && let Some(ch) = char::from_u32(code)
                        {
                            out.push(ch);
                        }
                    }
                    Some(other) => out.push(other),
                    None => break,
                }
            } else {
                out.push(c);
            }
        }
        out
    } else {
        trimmed.to_string()
    }
}

fn create_controller_with_privacy(
    is_private: bool,
    env: &ICoreWebView2Environment,
    hwnd: HWND,
    handler: &ICoreWebView2CreateCoreWebView2ControllerCompletedHandler,
) -> windows_core::Result<()> {
    if is_private
        && let Ok(env10) = env.cast::<ICoreWebView2Environment10>()
        && let Ok(opts) = unsafe { env10.CreateCoreWebView2ControllerOptions() }
    {
        unsafe {
            let _ = opts.SetIsInPrivateModeEnabled(true);
            return env10.CreateCoreWebView2ControllerWithOptions(hwnd, &opts, handler);
        }
    }
    unsafe { env.CreateCoreWebView2Controller(hwnd, handler) }
}

fn read_webview_audio_state(wv8: &ICoreWebView2_8) -> (bool, bool) {
    let mut playing = BOOL(0);
    let mut muted = BOOL(0);
    unsafe {
        let _ = wv8.IsDocumentPlayingAudio(&mut playing);
        let _ = wv8.IsMuted(&mut muted);
    }
    (playing.as_bool(), muted.as_bool())
}

fn register_audio_handlers(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: &EventSink,
) -> (Option<i64>, Option<i64>) {
    let Ok(wv8) = webview.cast::<ICoreWebView2_8>() else {
        return (None, None);
    };

    let sink_audio = Rc::clone(sink);
    let epoch_audio = Rc::clone(&epoch);
    let audio_handler: ICoreWebView2IsDocumentPlayingAudioChangedEventHandler =
        IsDocumentPlayingAudioChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender
                && let Ok(wv8) = wv.cast::<ICoreWebView2_8>()
            {
                let (is_playing_audio, is_muted) = read_webview_audio_state(&wv8);
                sink_audio(WebViewEvent::AudioStateChanged {
                    tab_id,
                    epoch: epoch_audio.get(),
                    is_playing_audio,
                    is_muted,
                });
            }
            Ok(())
        }));
    let mut audio_token = 0i64;
    let audio_tok =
        if unsafe { wv8.add_IsDocumentPlayingAudioChanged(&audio_handler, &mut audio_token) }
            .is_ok()
        {
            Some(audio_token)
        } else {
            None
        };

    let sink_mute = Rc::clone(sink);
    let epoch_mute = epoch;
    let mute_handler: ICoreWebView2IsMutedChangedEventHandler =
        IsMutedChangedEventHandler::create(Box::new(move |sender, _args| {
            if let Some(wv) = sender
                && let Ok(wv8) = wv.cast::<ICoreWebView2_8>()
            {
                let (is_playing_audio, is_muted) = read_webview_audio_state(&wv8);
                sink_mute(WebViewEvent::AudioStateChanged {
                    tab_id,
                    epoch: epoch_mute.get(),
                    is_playing_audio,
                    is_muted,
                });
            }
            Ok(())
        }));
    let mut mute_token = 0i64;
    let mute_tok = if unsafe { wv8.add_IsMutedChanged(&mute_handler, &mut mute_token) }.is_ok() {
        Some(mute_token)
    } else {
        None
    };

    (audio_tok, mute_tok)
}

fn register_nav_completed(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2NavigationCompletedEventHandler =
        NavigationCompletedEventHandler::create(Box::new(
            move |sender, args: Option<ICoreWebView2NavigationCompletedEventArgs>| {
                let mut is_success = BOOL::default();
                let mut status = 0i32;
                let mut http_status = 0i32;
                let mut nav_id = 0u64;
                if let Some(args) = args {
                    unsafe {
                        let _ = args.IsSuccess(&mut is_success);
                        let _ = args.NavigationId(&mut nav_id);
                        let mut err_status = Default::default();
                        if args.WebErrorStatus(&mut err_status).is_ok() {
                            status = err_status.0;
                        }
                        if let Ok(args2) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>()
                        {
                            let _ = args2.HttpStatusCode(&mut http_status);
                        }
                    }
                }
                let (uri, title) = if let Some(wv) = sender {
                    read_webview_state(&wv)
                } else {
                    (String::new(), String::new())
                };

                sink(WebViewEvent::NavigationCompleted {
                    tab_id,
                    epoch: epoch.get(),
                    navigation_id: nav_id,
                    is_success: is_success.as_bool(),
                    web_error_status: status,
                    http_status_code: http_status,
                    uri,
                    title,
                });
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        webview
            .add_NavigationCompleted(&handler, &mut token)
            .map_err(|e| format!("add_NavigationCompleted failed: {e}"))?;
    }
    Ok(token)
}

fn register_web_message_received(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2WebMessageReceivedEventHandler =
        WebMessageReceivedEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2WebMessageReceivedEventArgs>| {
                if let Some(args) = args {
                    let mut pwstr = windows_core::PWSTR::null();
                    let msg = unsafe {
                        if args.TryGetWebMessageAsString(&mut pwstr).is_ok() {
                            take_pwstr(pwstr)
                        } else {
                            String::new()
                        }
                    };
                    let mut source_pwstr = windows_core::PWSTR::null();
                    let source = unsafe {
                        if args.Source(&mut source_pwstr).is_ok() {
                            take_pwstr(source_pwstr)
                        } else {
                            String::new()
                        }
                    };
                    if !msg.is_empty() {
                        sink(WebViewEvent::WebMessageReceived {
                            tab_id,
                            epoch: epoch.get(),
                            source,
                            message: msg,
                        });
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        webview
            .add_WebMessageReceived(&handler, &mut token)
            .map_err(|e| format!("add_WebMessageReceived failed: {e}"))?;
    }
    Ok(token)
}

fn read_download_operation_progress(op: &ICoreWebView2DownloadOperation) -> (u64, Option<u64>) {
    unsafe {
        let mut recv = 0i64;
        let _ = op.BytesReceived(&mut recv);
        let mut total = -1i64;
        let _ = op.TotalBytesToReceive(&mut total);
        let bytes_received = recv.max(0) as u64;
        let total_bytes = if total > 0 { Some(total as u64) } else { None };
        (bytes_received, total_bytes)
    }
}

fn register_new_window_requested(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    sink: EventSink,
) -> Result<i64, String> {
    let handler: ICoreWebView2NewWindowRequestedEventHandler =
        NewWindowRequestedEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2NewWindowRequestedEventArgs>| {
                if let Some(args) = args {
                    let mut user_init = BOOL::from(false);
                    let mut pwstr = windows_core::PWSTR::null();
                    let (is_user_initiated, uri, has_popup_features) = unsafe {
                        let _ = args.IsUserInitiated(&mut user_init);
                        let uri_str = if args.Uri(&mut pwstr).is_ok() {
                            take_pwstr(pwstr)
                        } else {
                            String::new()
                        };
                        let mut popup_features = false;
                        if let Ok(features) = args.WindowFeatures() {
                            let mut has_pos = BOOL::from(false);
                            let mut has_size = BOOL::from(false);
                            let _ = features.HasPosition(&mut has_pos);
                            let _ = features.HasSize(&mut has_size);
                            popup_features = has_pos.as_bool() || has_size.as_bool();
                        }
                        (user_init.as_bool(), uri_str, popup_features)
                    };
                    let lower = uri.trim().to_ascii_lowercase();
                    let is_http = lower.starts_with("http://") || lower.starts_with("https://");
                    // Route ordinary user-initiated HTTP(S) links into KitBW's tab strip.
                    // Leave script/non-user popups or sized/positioned popup windows for WebView2's popup protections.
                    if is_user_initiated && !has_popup_features && is_http {
                        unsafe {
                            let _ = args.SetHandled(true);
                        }
                        sink(WebViewEvent::NewWindowRequested {
                            tab_id,
                            epoch: epoch.get(),
                            uri,
                            is_user_initiated,
                        });
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        webview
            .add_NewWindowRequested(&handler, &mut token)
            .map_err(|e| format!("add_NewWindowRequested failed: {e}"))?;
    }
    Ok(token)
}

fn register_permission_requested(
    webview: &ICoreWebView2,
    _owner_hwnd: HWND,
    permissions: Rc<std::cell::RefCell<crate::permissions::SitePermissionsStore>>,
    sink: EventSink,
) -> Option<i64> {
    use crate::permissions::{PermissionDecision, SitePermissionKind};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_KIND_CAMERA, COREWEBVIEW2_PERMISSION_KIND_MICROPHONE,
        COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS, COREWEBVIEW2_PERMISSION_STATE_ALLOW,
        COREWEBVIEW2_PERMISSION_STATE_DENY, ICoreWebView2PermissionRequestedEventArgs,
        ICoreWebView2PermissionRequestedEventHandler,
    };
    use webview2_com::PermissionRequestedEventHandler;
    let handler: ICoreWebView2PermissionRequestedEventHandler =
        PermissionRequestedEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2PermissionRequestedEventArgs>| {
                let Some(args) = args else {
                    return Ok(());
                };
                unsafe {
                    let mut raw_kind = Default::default();
                    let _ = args.PermissionKind(&mut raw_kind);
                    let site_kind = if raw_kind == COREWEBVIEW2_PERMISSION_KIND_CAMERA {
                        Some(SitePermissionKind::Camera)
                    } else if raw_kind == COREWEBVIEW2_PERMISSION_KIND_MICROPHONE {
                        Some(SitePermissionKind::Microphone)
                    } else if raw_kind == COREWEBVIEW2_PERMISSION_KIND_NOTIFICATIONS {
                        Some(SitePermissionKind::Notifications)
                    } else {
                        None
                    };
                    let Some(kind) = site_kind else {
                        return Ok(());
                    };
                    let mut uri_ptr = windows_core::PWSTR::null();
                    let _ = args.Uri(&mut uri_ptr);
                    let uri = take_pwstr(uri_ptr);
                    let origin = origin_from_uri(&uri).unwrap_or(uri);
                    if let Some(saved) = permissions.borrow().get(&origin, kind) {
                        let state = match saved {
                            PermissionDecision::Allow => COREWEBVIEW2_PERMISSION_STATE_ALLOW,
                            PermissionDecision::Deny => COREWEBVIEW2_PERMISSION_STATE_DENY,
                        };
                        let _ = args.SetState(state);
                        sink(WebViewEvent::PermissionDecided {
                            origin,
                            kind,
                            allowed: saved == PermissionDecision::Allow,
                        });
                    } else {
                        let deferral = args.GetDeferral().ok();
                        sink(WebViewEvent::PermissionPromptRequested {
                            origin,
                            kind,
                            args,
                            deferral,
                        });
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        if webview
            .add_PermissionRequested(&handler, &mut token)
            .is_ok()
        {
            Some(token)
        } else {
            None
        }
    }
}

fn register_web_resource_requested(
    webview: &ICoreWebView2,
    env: Option<&ICoreWebView2Environment>,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    blocker: Rc<std::cell::RefCell<crate::blocker::BlockerEngine>>,
    active_page_url: Rc<std::cell::RefCell<Option<String>>>,
    sink: EventSink,
) -> Option<i64> {
    let env_clone = env.cloned()?;
    let star_w = pwstr_from_str("*");
    unsafe {
        let _ = webview.AddWebResourceRequestedFilter(
            PCWSTR(star_w.as_ptr()),
            COREWEBVIEW2_WEB_RESOURCE_CONTEXT_ALL,
        );
    }
    let handler: ICoreWebView2WebResourceRequestedEventHandler =
        WebResourceRequestedEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2WebResourceRequestedEventArgs>| {
                let Some(args) = args else {
                    return Ok(());
                };
                unsafe {
                    let mut ctx = Default::default();
                    let _ = args.ResourceContext(&mut ctx);
                    let is_document = ctx == COREWEBVIEW2_WEB_RESOURCE_CONTEXT_DOCUMENT;
                    let Ok(req) = args.Request() else {
                        return Ok(());
                    };
                    let mut uri_ptr = windows_core::PWSTR::null();
                    if req.Uri(&mut uri_ptr).is_err() {
                        return Ok(());
                    }
                    let uri = take_pwstr(uri_ptr);
                    if is_document {
                        *active_page_url.borrow_mut() = Some(uri);
                        return Ok(());
                    }
                    let should_block = blocker.borrow().should_block_request(
                        active_page_url.borrow().as_deref(),
                        &uri,
                        false,
                    );
                    if should_block {
                        let reason_w = pwstr_from_str("Blocked");
                        let headers_w = pwstr_from_str("Content-Type: text/plain");
                        if let Ok(resp) = env_clone.CreateWebResourceResponse(
                            None,
                            403,
                            PCWSTR(reason_w.as_ptr()),
                            PCWSTR(headers_w.as_ptr()),
                        ) {
                            let _ = args.SetResponse(Some(&resp));
                            sink(WebViewEvent::ResourceBlocked {
                                tab_id,
                                epoch: epoch.get(),
                                url: uri,
                            });
                        }
                    }
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        if webview
            .add_WebResourceRequested(&handler, &mut token)
            .is_ok()
        {
            Some(token)
        } else {
            None
        }
    }
}

fn origin_from_uri(uri: &str) -> Option<String> {
    let trimmed = uri.trim();
    let (scheme, rest) = trimmed.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty() {
        return None;
    }
    Some(format!(
        "{}://{}",
        scheme.to_ascii_lowercase(),
        host.to_ascii_lowercase()
    ))
}

fn register_download_starting(
    webview: &ICoreWebView2,
    tab_id: TabId,
    epoch: Rc<Cell<u64>>,
    next_download_id: Rc<Cell<u64>>,
    active_downloads: Rc<RefCell<HashMap<u64, ICoreWebView2DownloadOperation>>>,
    sink: EventSink,
) -> Option<i64> {
    let Ok(wv4) = webview.cast::<ICoreWebView2_4>() else {
        return None;
    };
    let handler: ICoreWebView2DownloadStartingEventHandler =
        DownloadStartingEventHandler::create(Box::new(
            move |_sender, args: Option<ICoreWebView2DownloadStartingEventArgs>| {
                let Some(args) = args else {
                    return Ok(());
                };
                unsafe {
                    // Suppress WebView2's built-in download UI popup while keeping all WebView2 security defaults
                    // and SmartScreen/download protections active on the transfer pipeline.
                    let _ = args.SetHandled(true);
                    let Ok(operation) = args.DownloadOperation() else {
                        return Ok(());
                    };
                    let download_id = next_download_id.get();
                    next_download_id.set(download_id.wrapping_add(1));
                    active_downloads
                        .borrow_mut()
                        .insert(download_id, operation.clone());

                    let mut uri_pwstr = windows_core::PWSTR::null();
                    let uri = if operation.Uri(&mut uri_pwstr).is_ok() {
                        take_pwstr(uri_pwstr)
                    } else {
                        String::new()
                    };

                    let mut res_pwstr = windows_core::PWSTR::null();
                    let default_result_path = if args.ResultFilePath(&mut res_pwstr).is_ok() {
                        take_pwstr(res_pwstr)
                    } else {
                        String::new()
                    };

                    let (_, total_bytes) = read_download_operation_progress(&operation);
                    let deferral = args.GetDeferral().ok();

                    // Register BytesReceivedChanged and StateChanged on the download operation
                    let sink_bytes = Rc::clone(&sink);
                    let epoch_bytes = Rc::clone(&epoch);
                    let bytes_handler: ICoreWebView2BytesReceivedChangedEventHandler =
                        BytesReceivedChangedEventHandler::create(Box::new(move |sender, _args| {
                            if let Some(op) = sender {
                                let (bytes_received, total_bytes) =
                                    read_download_operation_progress(&op);
                                sink_bytes(WebViewEvent::DownloadProgressChanged {
                                    tab_id,
                                    epoch: epoch_bytes.get(),
                                    download_id,
                                    bytes_received,
                                    total_bytes,
                                });
                            }
                            Ok(())
                        }));
                    let mut bytes_token = 0i64;
                    let _ = operation.add_BytesReceivedChanged(&bytes_handler, &mut bytes_token);

                    let sink_state = Rc::clone(&sink);
                    let epoch_state = Rc::clone(&epoch);
                    let active_downloads_state = Rc::clone(&active_downloads);
                    let state_handler: ICoreWebView2StateChangedEventHandler =
                        StateChangedEventHandler::create(Box::new(move |sender, _args| {
                            if let Some(op) = sender {
                                let mut st = COREWEBVIEW2_DOWNLOAD_STATE::default();
                                let _ = op.State(&mut st);
                                let mut ir = COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON::default();
                                let _ = op.InterruptReason(&mut ir);
                                let mut can_resume_bool = windows_core::BOOL(0);
                                let can_resume = op.CanResume(&mut can_resume_bool).is_ok()
                                    && can_resume_bool.as_bool();
                                if st == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED
                                    || (st == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED
                                        && !can_resume
                                        && ir != COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_PAUSED)
                                {
                                    active_downloads_state.borrow_mut().remove(&download_id);
                                }
                                let (bytes_received, total_bytes) =
                                    read_download_operation_progress(&op);
                                let mut rpath_pwstr = windows_core::PWSTR::null();
                                let result_file_path =
                                    if op.ResultFilePath(&mut rpath_pwstr).is_ok() {
                                        take_pwstr(rpath_pwstr)
                                    } else {
                                        String::new()
                                    };
                                sink_state(WebViewEvent::DownloadStateChanged {
                                    tab_id,
                                    epoch: epoch_state.get(),
                                    download_id,
                                    state: st.0,
                                    interrupt_reason: ir.0,
                                    bytes_received,
                                    total_bytes,
                                    result_file_path,
                                    can_resume,
                                });
                            }
                            Ok(())
                        }));
                    let mut state_token = 0i64;
                    let _ = operation.add_StateChanged(&state_handler, &mut state_token);

                    sink(WebViewEvent::DownloadStarting {
                        tab_id,
                        epoch: epoch.get(),
                        download_id,
                        uri,
                        default_result_path,
                        total_bytes,
                        operation,
                        args,
                        deferral,
                        bytes_token,
                        state_token,
                    });
                }
                Ok(())
            },
        ));
    let mut token = 0i64;
    unsafe {
        wv4.add_DownloadStarting(&handler, &mut token)
            .ok()
            .map(|()| token)
    }
}

fn extract_matching_cdp_cookies(json: &str, host_match: &str) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    let search_slice = json.find('[').map(|i| &json[i..]).unwrap_or(json);
    let mut pos = 0usize;
    while let Some(rel_obj) = search_slice[pos..].find('{') {
        let start = pos + rel_obj;
        let Some(rel_end) = search_slice[start..].find('}') else {
            break;
        };
        let obj = &search_slice[start..=start + rel_end];
        if obj.contains("\"name\"") && obj.contains("\"domain\"") {
            let name = extract_json_str(obj, "name");
            let domain = extract_json_str(obj, "domain");
            let path = extract_json_str(obj, "path").unwrap_or_else(|| "/".to_string());
            if let (Some(n), Some(d)) = (name, domain) {
                let clean_dom = d.trim().trim_start_matches('.').to_ascii_lowercase();
                if clean_dom == host_match || clean_dom.ends_with(&format!(".{host_match}")) {
                    out.push((n, d, path));
                }
            }
        }
        pos = start + rel_end + 1;
    }
    out
}

fn extract_json_str(obj: &str, key: &str) -> Option<String> {
    let needle = format!("\"{key}\"");
    let idx = obj.find(&needle)?;
    let mut rest = obj[idx + needle.len()..].trim_start();
    if !rest.starts_with(':') {
        return None;
    }
    rest = rest[1..].trim_start();
    if !rest.starts_with('"') {
        return None;
    }
    rest = &rest[1..];
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(esc) = chars.next() {
                out.push(esc);
            }
        } else if c == '"' {
            return Some(out);
        } else {
            out.push(c);
        }
    }
    None
}

fn clear_webview_site_data_for_origin(
    webview: &ICoreWebView2,
    origin: &str,
    sink: &EventSink,
) -> bool {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;

    let origin_str = origin.trim().to_string();
    if origin_str.is_empty() {
        return false;
    }

    let remaining = Rc::new(Cell::new(2u8));
    let cleared_cookies = Rc::new(Cell::new(0usize));
    let cookies_ok = Rc::new(Cell::new(false));
    let storage_ok = Rc::new(Cell::new(false));

    let maybe_finish = {
        let origin_done = origin_str.clone();
        let remaining = Rc::clone(&remaining);
        let cleared_cookies = Rc::clone(&cleared_cookies);
        let cookies_ok = Rc::clone(&cookies_ok);
        let storage_ok = Rc::clone(&storage_ok);
        let sink = Rc::clone(sink);
        move || {
            let left = remaining.get().saturating_sub(1);
            remaining.set(left);
            if left == 0 {
                sink(WebViewEvent::SiteDataCleared {
                    origin: origin_done.clone(),
                    cleared_cookies: cleared_cookies.get(),
                    storage_cleared: storage_ok.get(),
                    ok: cookies_ok.get() || storage_ok.get(),
                });
            }
        }
    };

    // 1. Delete all cookies (including HttpOnly) for this origin's host via CDP Network.getAllCookies + Network.deleteCookies
    let target_host = origin_str
        .split_once("://")
        .map(|(_, r)| r)
        .unwrap_or(&origin_str)
        .split([':', '/', '?', '#'])
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let mut dispatched_cookies = false;
    if !target_host.is_empty() {
        let get_method_w = pwstr_from_str("Network.getAllCookies");
        let get_params_w = pwstr_from_str("{}");
        let cleared_c = Rc::clone(&cleared_cookies);
        let c_ok = Rc::clone(&cookies_ok);
        let finish_c = maybe_finish.clone();
        let host_match = target_host;
        let wv_for_del = webview.clone();
        let handler =
            CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |res, json_str| {
                if res.is_ok() {
                    let cookies = extract_matching_cdp_cookies(&json_str, &host_match);
                    if cookies.is_empty() {
                        c_ok.set(true);
                        finish_c();
                    } else {
                        let pending_del = Rc::new(Cell::new(cookies.len()));
                        for (name, domain, path) in cookies {
                            let del_m = pwstr_from_str("Network.deleteCookies");
                            let esc = |s: &str| s.replace('\\', "\\\\").replace('"', "\\\"");
                            let del_p = pwstr_from_str(&format!(
                                "{{\"name\":\"{}\",\"domain\":\"{}\",\"path\":\"{}\"}}",
                                esc(&name),
                                esc(&domain),
                                esc(&path)
                            ));
                            let pd = Rc::clone(&pending_del);
                            let cc = Rc::clone(&cleared_c);
                            let cok = Rc::clone(&c_ok);
                            let fc = finish_c.clone();
                            let del_h = CallDevToolsProtocolMethodCompletedHandler::create(
                                Box::new(move |dres, _| {
                                    if dres.is_ok() {
                                        cc.set(cc.get() + 1);
                                        cok.set(true);
                                    }
                                    let left = pd.get().saturating_sub(1);
                                    pd.set(left);
                                    if left == 0 {
                                        fc();
                                    }
                                    Ok(())
                                }),
                            );
                            if unsafe {
                                wv_for_del.CallDevToolsProtocolMethod(
                                    PCWSTR(del_m.as_ptr()),
                                    PCWSTR(del_p.as_ptr()),
                                    &del_h,
                                )
                            }
                            .is_err()
                            {
                                let left = pending_del.get().saturating_sub(1);
                                pending_del.set(left);
                                if left == 0 {
                                    finish_c();
                                }
                            }
                        }
                    }
                } else {
                    finish_c();
                }
                Ok(())
            }));
        if unsafe {
            webview.CallDevToolsProtocolMethod(
                PCWSTR(get_method_w.as_ptr()),
                PCWSTR(get_params_w.as_ptr()),
                &handler,
            )
        }
        .is_ok()
        {
            dispatched_cookies = true;
        }
    }
    if !dispatched_cookies {
        maybe_finish();
    }

    // 2. Clear origin-scoped DOM storage (localStorage, IndexedDB, CacheStorage, ServiceWorkers, WebSQL)
    let mut dispatched_storage = false;
    let escaped_origin = origin_str.replace('\\', "\\\\").replace('"', "\\\"");
    let cdp_method_w = pwstr_from_str("Storage.clearDataForOrigin");
    let cdp_params_w = pwstr_from_str(&format!(
        "{{\"origin\":\"{escaped_origin}\",\"storageTypes\":\"local_storage,indexeddb,cache_storage,service_workers,websql\"}}"
    ));
    let s_ok = Rc::clone(&storage_ok);
    let finish_s = maybe_finish.clone();
    let cdp_handler =
        CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |res, _json_res| {
            if res.is_ok() {
                s_ok.set(true);
            }
            finish_s();
            Ok(())
        }));
    if unsafe {
        webview.CallDevToolsProtocolMethod(
            PCWSTR(cdp_method_w.as_ptr()),
            PCWSTR(cdp_params_w.as_ptr()),
            &cdp_handler,
        )
    }
    .is_ok()
    {
        dispatched_storage = true;
    }
    if !dispatched_storage {
        maybe_finish();
    }

    // Also clear sessionStorage if the active document is on this origin
    let js = format!(
        "(function(){{try{{if(location.origin.toLowerCase()==='{}'){{sessionStorage.clear();}}}}catch(e){{}}}})();",
        origin_str.to_ascii_lowercase().replace('\'', "\\'")
    );
    let js_w = pwstr_from_str(&js);
    let js_h = ExecuteScriptCompletedHandler::create(Box::new(|_e, _r| Ok(())));
    unsafe {
        let _ = webview.ExecuteScript(PCWSTR(js_w.as_ptr()), &js_h);
    }

    dispatched_cookies || dispatched_storage
}

impl WebViewHost {
    pub fn clear_site_data_when_parked(
        &mut self,
        parent_hwnd: HWND,
        origin: String,
        sink: EventSink,
    ) -> bool {
        if let Some(anchor) = self.anchor_controller.borrow().as_ref()
            && let Ok(wv) = unsafe { anchor.CoreWebView2() }
        {
            return clear_webview_site_data_for_origin(&wv, &origin, &sink);
        }
        let eph_slot = Rc::clone(&self.ephemeral_clear_controller);
        let is_private = self.is_private;
        let run_on_env = move |env: &ICoreWebView2Environment,
                               parent_hwnd: HWND,
                               origin: String,
                               sink: EventSink,
                               eph_slot: Rc<
            std::cell::RefCell<Option<ICoreWebView2Controller>>,
        >|
              -> bool {
            let sink_ctrl = Rc::clone(&sink);
            let origin_ctrl = origin;
            let keep_env = env.clone();
            let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(
                move |res, controller| {
                    let _keep_env_ref = &keep_env;
                    if let (Ok(()), Some(ctrl)) = (res, controller) {
                        let _ = unsafe { ctrl.SetIsVisible(false) };
                        if let Ok(wv) = unsafe { ctrl.CoreWebView2() } {
                            if let Some(old) = eph_slot.borrow_mut().replace(ctrl) {
                                unsafe {
                                    let _ = old.Close();
                                }
                            }
                            if !clear_webview_site_data_for_origin(&wv, &origin_ctrl, &sink_ctrl) {
                                if let Some(c) = eph_slot.borrow_mut().take() {
                                    unsafe {
                                        let _ = c.Close();
                                    }
                                }
                                sink_ctrl(WebViewEvent::SiteDataCleared {
                                    origin: origin_ctrl.clone(),
                                    cleared_cookies: 0,
                                    storage_cleared: false,
                                    ok: false,
                                });
                            }
                        } else {
                            unsafe {
                                let _ = ctrl.Close();
                            }
                        }
                    } else {
                        sink_ctrl(WebViewEvent::SiteDataCleared {
                            origin: origin_ctrl.clone(),
                            cleared_cookies: 0,
                            storage_cleared: false,
                            ok: false,
                        });
                    }
                    Ok(())
                },
            ));
            create_controller_with_privacy(is_private, env, parent_hwnd, &handler).is_ok()
        };

        if let Some(env) = &self.environment {
            return run_on_env(env, parent_hwnd, origin, sink, eph_slot);
        }

        let udf_w = pwstr_from_str(&self.user_data_folder);
        let sink_env = Rc::clone(&sink);
        let env_handler =
            CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |res, env| {
                if let (Ok(()), Some(env)) = (res, env) {
                    if !run_on_env(
                        &env,
                        parent_hwnd,
                        origin.clone(),
                        Rc::clone(&sink_env),
                        Rc::clone(&eph_slot),
                    ) {
                        sink_env(WebViewEvent::SiteDataCleared {
                            origin: origin.clone(),
                            cleared_cookies: 0,
                            storage_cleared: false,
                            ok: false,
                        });
                    }
                } else {
                    sink_env(WebViewEvent::SiteDataCleared {
                        origin: origin.clone(),
                        cleared_cookies: 0,
                        storage_cleared: false,
                        ok: false,
                    });
                }
                Ok(())
            }));
        let env_opts = self.build_env_options();
        unsafe {
            CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                PCWSTR(udf_w.as_ptr()),
                env_opts.as_ref(),
                &env_handler,
            )
        }
        .is_ok()
    }
}

pub fn complete_permission_prompt(
    args: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2PermissionRequestedEventArgs,
    deferral: Option<&ICoreWebView2Deferral>,
    allowed: bool,
) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        COREWEBVIEW2_PERMISSION_STATE_ALLOW, COREWEBVIEW2_PERMISSION_STATE_DENY,
    };
    let state = if allowed {
        COREWEBVIEW2_PERMISSION_STATE_ALLOW
    } else {
        COREWEBVIEW2_PERMISSION_STATE_DENY
    };
    unsafe {
        let _ = args.SetState(state);
        if let Some(d) = deferral {
            let _ = d.Complete();
        }
    }
}

fn copy_istream_png_to_clipboard(
    stream: &windows::Win32::System::Com::IStream,
) -> Result<(), String> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Graphics::Gdi::{DeleteObject, HBITMAP, HGDIOBJ};
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    use windows_core::s;

    type FnCreateBitmapFromStream =
        unsafe extern "system" fn(*mut std::ffi::c_void, *mut usize) -> i32;
    type FnCreateHBitmapFromBitmap =
        unsafe extern "system" fn(usize, *mut *mut std::ffi::c_void, u32) -> i32;
    type FnDisposeImage = unsafe extern "system" fn(usize) -> i32;

    let dll_w = pwstr_from_str("gdiplus.dll");
    let hmod = unsafe { LoadLibraryW(PCWSTR(dll_w.as_ptr())) }
        .map_err(|e| format!("LoadLibraryW(gdiplus.dll) failed: {e}"))?;
    let p_create = unsafe { GetProcAddress(hmod, s!("GdipCreateBitmapFromStream")) }
        .ok_or_else(|| "GdipCreateBitmapFromStream missing".to_string())?;
    let p_hbmp = unsafe { GetProcAddress(hmod, s!("GdipCreateHBITMAPFromBitmap")) }
        .ok_or_else(|| "GdipCreateHBITMAPFromBitmap missing".to_string())?;
    let p_disp = unsafe { GetProcAddress(hmod, s!("GdipDisposeImage")) }
        .ok_or_else(|| "GdipDisposeImage missing".to_string())?;

    let create_from_stream: FnCreateBitmapFromStream = unsafe { std::mem::transmute(p_create) };
    let create_hbmp: FnCreateHBitmapFromBitmap = unsafe { std::mem::transmute(p_hbmp) };
    let dispose_image: FnDisposeImage = unsafe { std::mem::transmute(p_disp) };

    let mut gp_bmp: usize = 0;
    let st1 = unsafe { create_from_stream(stream.as_raw(), &raw mut gp_bmp) };
    if st1 != 0 || gp_bmp == 0 {
        return Err(format!("GdipCreateBitmapFromStream failed ({st1})"));
    }

    let mut raw_hbmp: *mut std::ffi::c_void = std::ptr::null_mut();
    let st2 = unsafe { create_hbmp(gp_bmp, &raw mut raw_hbmp, 0xFF00_0000) };
    unsafe {
        let _ = dispose_image(gp_bmp);
    }
    if st2 != 0 || raw_hbmp.is_null() {
        return Err(format!("GdipCreateHBITMAPFromBitmap failed ({st2})"));
    }
    let hbmp = HBITMAP(raw_hbmp);

    if unsafe { OpenClipboard(None) }.is_err() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
        }
        return Err("OpenClipboard failed".to_string());
    }
    let mut result = Ok(());
    if unsafe { EmptyClipboard() }.is_err() {
        result = Err("EmptyClipboard failed".to_string());
    } else if unsafe { SetClipboardData(2, Some(HANDLE(hbmp.0))) }.is_err() {
        result = Err("SetClipboardData(CF_BITMAP) failed".to_string());
    }
    unsafe {
        let _ = CloseClipboard();
    }
    if result.is_err() {
        unsafe {
            let _ = DeleteObject(HGDIOBJ(hbmp.0));
        }
    }
    result
}
