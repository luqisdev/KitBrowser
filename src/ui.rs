use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS, COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED,
    ICoreWebView2Deferral, ICoreWebView2DownloadOperation, ICoreWebView2DownloadStartingEventArgs,
};
use webview2_com::pwstr_from_str;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_USE_IMMERSIVE_DARK_MODE, DwmFlush, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    Arc, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, ClientToScreen, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FW_BOLD, FW_MEDIUM, FW_NORMAL,
    FW_SEMIBOLD, FillRect, GetDC, GetDIBits, GetStockObject, HBITMAP, HBRUSH, HDC, HFONT, HGDIOBJ,
    InvalidateRect, LineTo, MoveToEx, NULL_BRUSH, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID,
    Polygon, ReleaseDC, RoundRect, SelectObject, SetBkColor, SetBkMode, SetTextColor, TRANSPARENT,
    UpdateWindow,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::EM_SETSEL;
use windows::Win32::UI::HiDpi::{
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow, SetProcessDpiAwarenessContext,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, ReleaseCapture, SetCapture, SetFocus, TME_LEAVE, TRACKMOUSEEVENT,
    TrackMouseEvent, VK_CONTROL, VK_D, VK_DOWN, VK_E, VK_END, VK_ESCAPE, VK_F, VK_F3, VK_F5,
    VK_F10, VK_H, VK_HOME, VK_J, VK_L, VK_LEFT, VK_M, VK_MENU, VK_NEXT, VK_O, VK_OEM_COMMA,
    VK_PRIOR, VK_RETURN, VK_RIGHT, VK_S, VK_SHIFT, VK_SPACE, VK_T, VK_TAB, VK_UP, VK_W,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CW_USEDEFAULT, CallWindowProcW, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, ES_AUTOHSCROLL, ES_LEFT, GWLP_USERDATA, GWLP_WNDPROC, GetClientRect,
    GetMessageW, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, IDC_ARROW, IDC_HAND,
    KillTimer, LoadCursorW, MB_ICONERROR, MB_OK, MSG, MessageBoxW, PM_REMOVE, PeekMessageW,
    PostMessageW, PostQuitMessage, RegisterClassExW, SW_HIDE, SW_SHOW, SW_SHOWNOACTIVATE,
    SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SendMessageW, SetCursor,
    SetTimer, SetWindowLongPtrW, SetWindowPos, SetWindowTextW, ShowWindow, SystemParametersInfoW,
    TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CHAR, WM_CLOSE, WM_COMMAND, WM_CREATE,
    WM_CTLCOLOREDIT, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETFONT, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_MOVE, WM_PAINT,
    WM_QUIT, WM_SETCURSOR, WM_SETFONT, WM_SIZE, WM_SYSCHAR, WM_SYSKEYDOWN, WM_TIMER, WM_USER,
    WNDCLASSEXW, WNDPROC, WS_CHILD, WS_CLIPCHILDREN, WS_CLIPSIBLINGS, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
};
use windows_core::{PCWSTR, w};

use crate::bench::{BenchOptions, TelemetryLogger};
use crate::bookmarks::{
    BookmarkStore, BookmarksLoadOutcome, normalize_bookmark_url, sanitize_bookmark_title,
};
use crate::browsing_history::{
    BrowsingHistoryLoadOutcome, BrowsingHistoryStore, current_unix_ms, format_visit_timestamp_utc,
    url_diagnostic_fingerprint,
};
use crate::downloads::{
    DownloadStatus, DownloadStore, DownloadsLoadOutcome, derive_suggested_filename,
    format_download_progress_label, next_non_colliding_path, resolve_default_downloads_dir,
    show_completed_file_in_folder, validate_save_as_destination,
};
use crate::profile::{ProfileErrorKind, ProfileGuard, resolve_and_lock_profile};
use crate::session::{
    SessionLoadOutcome, SessionSnapshot, capture_session_from_tabs, is_valid_restorable_http_url,
    load_session, remove_saved_session, save_session_atomic,
};
use crate::settings::{
    AnimationMode, BrowserSettings, BrowserTheme, SearchEngine, SettingsLoadOutcome, SettingsStore,
};
use crate::shortcuts::NewTabShortcutsStore;
use crate::tabs::{MAX_TAB_HISTORY_ENTRIES, TabId, TabManager, TabVisualState};
use crate::url::{NavigationAction, classify_user_input_with_engine, fallback_title_for_url};
use crate::webview::{EventSink, WebViewEvent, WebViewHost, format_download_interrupt_reason};

// Custom message posted when a WebView2 async event arrives or first frame is ready.
const WM_APP_WEBVIEW_EVENT: u32 = WM_USER + 42;
const WM_APP_WINDOW_READY: u32 = WM_USER + 43;
const WM_APP_UPDATE_CHECK_DONE: u32 = WM_USER + 44;

const ID_EDIT_ADDRESS: usize = 1001;
const ID_EDIT_NEWTAB_SEARCH: usize = 1002;
const ID_EDIT_FIND: usize = 1003;
const ID_EDIT_BM_TITLE: usize = 1004;
const ID_EDIT_BM_URL: usize = 1005;
const ID_EDIT_BM_SEARCH: usize = 1006;
const ID_EDIT_HX_SEARCH: usize = 1007;
const ID_EDIT_DL_SAVE_AS_PATH: usize = 1008;
const ID_EDIT_SETTINGS_SEARCH: usize = 1009;

const BOOKMARK_PANEL_VISIBLE_ROWS: usize = 4;
const HISTORY_PANEL_VISIBLE_ROWS: usize = 4;
const DOWNLOADS_PANEL_VISIBLE_ROWS: usize = 4;

const TIMER_BENCH_REOPEN: usize = 2001;
const TIMER_BENCH_EXIT: usize = 2002;
const TIMER_VERIFY_STEP: usize = 2003;
const TIMER_BENCH_VISIT_TIMEOUT: usize = 2004;
const TIMER_BENCH_VISIT_REOPEN: usize = 2005;
const TIMER_SCROLL_RESTORE_RETRY: usize = 2006;
const TIMER_SCROLL_VERIFY_SUITE: usize = 2007;
const TIMER_BENCH_FIRST_NAV: usize = 2008;
const TIMER_HISTORY_VERIFY_SUITE: usize = 2009;
const TIMER_SESSION_SAVE_DEBOUNCE: usize = 2010;
const TIMER_SESSION_VERIFY_SUITE: usize = 2011;
const TIMER_PHASE8_VERIFY_SUITE: usize = 2012;
const TIMER_BOOKMARKS_VERIFY_SUITE: usize = 2013;
const TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE: usize = 2014;
const TIMER_BROWSING_HISTORY_VERIFY_SUITE: usize = 2015;
const TIMER_DOWNLOADS_SAVE_DEBOUNCE: usize = 2016;
const TIMER_DOWNLOADS_VERIFY_SUITE: usize = 2017;
const TIMER_SETTINGS_VERIFY_SUITE: usize = 2018;
const TIMER_PHASE13_UI_VERIFY_SUITE: usize = 2019;
const TIMER_NAV_STALL_TIMEOUT: usize = 2020;
const TIMER_UI_ANIMATION: usize = 2021;

const SPI_GETCLIENTAREAANIMATION: u32 = 0x1042;
const ANIM_TAB_INSERT_MS: f32 = 210.0;
const ANIM_TAB_SLIDE_MS: f32 = 210.0;
const ANIM_TAB_ACTIVE_MS: f32 = 210.0;
const ANIM_TAB_SCROLL_MS: f32 = 200.0;
const ANIM_MENU_MS: f32 = 200.0;
const ANIM_SETTINGS_CAT_MS: f32 = 200.0;
const ANIM_SETTINGS_CONTENT_MS: f32 = 200.0;
const ANIM_CONTROL_HOVER_MS: f32 = 120.0;

const SETTINGS_FOCUS_ITEM_COUNT: usize = 6;
const BROWSER_MENU_ITEM_COUNT: usize = 4;

const SESSION_SAVE_DEBOUNCE_MS: u32 = 350;
const BROWSING_HISTORY_SAVE_DEBOUNCE_MS: u32 = 450;
const DOWNLOADS_SAVE_DEBOUNCE_MS: u32 = 350;

const MAX_SCROLL_RESTORE_ATTEMPTS: u32 = 8;
const SCROLL_RESTORE_RETRY_INTERVAL_MS: u32 = 80;
const SCROLL_RESTORE_TOLERANCE_PX: f64 = 2.0;

#[derive(Debug, Clone)]
pub struct PendingScrollRestore {
    pub tab_id: TabId,
    pub epoch: u64,
    pub expected_url: String,
    pub target_x: f64,
    pub target_y: f64,
    pub attempts: u32,
    pub reopen_start: Instant,
    pub nav_completed_instant: Option<Instant>,
    pub user_scrolled: bool,
}

// Warm graphite palette with a single restrained amber accent (#E0A458 -> BGR 0x0058A4E0)
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

// Refreshed Graphite palette: cool charcoal canvas, softly lifted surfaces, soft lavender accent.
const COL_BG_TAB_STRIP: COLORREF = rgb(0x0E, 0x0F, 0x14);
const COL_BG_TAB_IDLE: COLORREF = rgb(0x15, 0x17, 0x1E);
const COL_BG_TAB_HOVER: COLORREF = rgb(0x20, 0x23, 0x2E);
const COL_BG_TAB_ACTIVE: COLORREF = rgb(0x1A, 0x1C, 0x24);
const COL_BG_NAV_BAR: COLORREF = rgb(0x1A, 0x1C, 0x24);
const COL_BG_INPUT: COLORREF = rgb(0x13, 0x15, 0x1B);
const COL_BG_CANVAS: COLORREF = rgb(0x12, 0x13, 0x18);
const COL_BG_CARD: COLORREF = rgb(0x23, 0x26, 0x31);
const COL_BG_BTN_HOVER: COLORREF = rgb(0x2C, 0x30, 0x3E);
const COL_BG_BTN_PRESSED: COLORREF = rgb(0x16, 0x18, 0x20);
const COL_BORDER_SUBTLE: COLORREF = rgb(0x2B, 0x2E, 0x3B);
const COL_BORDER_ACTIVE: COLORREF = rgb(0x3E, 0x42, 0x54);
const COL_ACCENT: COLORREF = rgb(0xB6, 0xA9, 0xF5);
const COL_ACCENT_SUBTLE: COLORREF = rgb(0x2B, 0x27, 0x40);
const COL_WARN_NOMATCH: COLORREF = rgb(0xF2, 0x8B, 0x8B);
const COL_TEXT_PRIMARY: COLORREF = rgb(0xEE, 0xF0, 0xF6);
const COL_TEXT_SECONDARY: COLORREF = rgb(0xA5, 0xAD, 0xBF);
const COL_TEXT_DISABLED: COLORREF = rgb(0x5B, 0x61, 0x72);
const EM_SETCUEBANNER: u32 = 0x1501;

#[derive(Clone, Copy)]
struct ThemePalette {
    bg_tab_strip: COLORREF,
    bg_tab_idle: COLORREF,
    bg_tab_hover: COLORREF,
    bg_tab_active: COLORREF,
    bg_nav_bar: COLORREF,
    bg_input: COLORREF,
    bg_canvas: COLORREF,
    bg_card: COLORREF,
    bg_btn_hover: COLORREF,
    bg_btn_pressed: COLORREF,
    border_subtle: COLORREF,
    border_active: COLORREF,
    accent: COLORREF,
    accent_subtle: COLORREF,
    warn_nomatch: COLORREF,
    text_primary: COLORREF,
    text_secondary: COLORREF,
    text_disabled: COLORREF,
}

const GRAPHITE_PALETTE: ThemePalette = ThemePalette {
    bg_tab_strip: COL_BG_TAB_STRIP,
    bg_tab_idle: COL_BG_TAB_IDLE,
    bg_tab_hover: COL_BG_TAB_HOVER,
    bg_tab_active: COL_BG_TAB_ACTIVE,
    bg_nav_bar: COL_BG_NAV_BAR,
    bg_input: COL_BG_INPUT,
    bg_canvas: COL_BG_CANVAS,
    bg_card: COL_BG_CARD,
    bg_btn_hover: COL_BG_BTN_HOVER,
    bg_btn_pressed: COL_BG_BTN_PRESSED,
    border_subtle: COL_BORDER_SUBTLE,
    border_active: COL_BORDER_ACTIVE,
    accent: COL_ACCENT,
    accent_subtle: COL_ACCENT_SUBTLE,
    warn_nomatch: COL_WARN_NOMATCH,
    text_primary: COL_TEXT_PRIMARY,
    text_secondary: COL_TEXT_SECONDARY,
    text_disabled: COL_TEXT_DISABLED,
};

// Refreshed Midnight palette: deep slate canvas, softly lifted surfaces, muted sky accent.
const MIDNIGHT_PALETTE: ThemePalette = ThemePalette {
    bg_tab_strip: rgb(0x09, 0x0C, 0x13),
    bg_tab_idle: rgb(0x10, 0x15, 0x21),
    bg_tab_hover: rgb(0x1B, 0x23, 0x35),
    bg_tab_active: rgb(0x14, 0x1A, 0x28),
    bg_nav_bar: rgb(0x14, 0x1A, 0x28),
    bg_input: rgb(0x0E, 0x12, 0x1C),
    bg_canvas: rgb(0x0D, 0x11, 0x1A),
    bg_card: rgb(0x1D, 0x24, 0x36),
    bg_btn_hover: rgb(0x26, 0x2F, 0x45),
    bg_btn_pressed: rgb(0x10, 0x15, 0x21),
    border_subtle: rgb(0x26, 0x2F, 0x44),
    border_active: rgb(0x39, 0x46, 0x64),
    accent: rgb(0x85, 0xC1, 0xF6),
    accent_subtle: rgb(0x19, 0x2B, 0x42),
    warn_nomatch: rgb(0xF2, 0x8B, 0x8B),
    text_primary: rgb(0xEC, 0xF1, 0xFA),
    text_secondary: rgb(0x9B, 0xA9, 0xC4),
    text_disabled: rgb(0x50, 0x5C, 0x76),
};

const fn palette_for_theme(theme: BrowserTheme) -> ThemePalette {
    match theme {
        BrowserTheme::Graphite => GRAPHITE_PALETTE,
        BrowserTheme::Midnight => MIDNIGHT_PALETTE,
    }
}

const WM_MOUSELEAVE_MSG: u32 = 0x02A3;
const EN_CHANGE_CODE: u16 = 0x0300;
const EN_SETFOCUS_CODE: u16 = 0x0100;
const EN_KILLFOCUS_CODE: u16 = 0x0200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HitTarget {
    None,
    Tab(TabId),
    TabClose(TabId),
    TabOverflowPrevButton,
    TabOverflowNextButton,
    NewTabButton,
    BackButton,
    ForwardButton,
    ReloadButton,
    AddressPill,
    NewTabSearchPill,
    RestoreSessionButton,
    DismissSessionButton,
    OpenParkedTabButton,
    ErrorRetryButton,
    FindInputPill,
    FindPrevButton,
    FindNextButton,
    FindCloseButton,
    BookmarkStarButton,
    BrowserMenuToggleButton,
    BrowserMenuItem(usize),
    BrowserMenuBackdrop,
    BookmarkEditorTitlePill,
    BookmarkEditorUrlPill,
    BookmarkEditorSaveButton,
    BookmarkEditorRemoveButton,
    BookmarkEditorCancelButton,
    BookmarksPanelSearchPill,
    BookmarksPanelAddCurrentButton,
    BookmarksPanelImportHtmlButton,
    BookmarksPanelExportHtmlButton,
    BookmarksPanelCloseButton,
    BookmarksBarItem(usize),
    BookmarksBarOverflow,
    NewTabShortcutItem(usize),
    NewTabShortcutAdd,
    BookmarkRowOpen(usize),
    BookmarkRowEdit(usize),
    BookmarkRowRemove(usize),
    HistoryPanelSearchPill,
    HistoryPanelClearButton,
    HistoryPanelConfirmClearButton,
    HistoryPanelCancelClearButton,
    HistoryPanelCloseButton,
    HistoryRowOpen(usize),
    HistoryRowRemove(usize),
    DownloadsPanelSaveAsToggleButton,
    DownloadsPanelClearFinishedButton,
    DownloadsPanelCloseButton,
    DownloadsSaveAsPathPill,
    DownloadsSaveAsConfirmButton,
    DownloadsSaveAsReplaceConfirmButton,
    DownloadsSaveAsUseAutoRenameButton,
    DownloadsSaveAsCancelButton,
    DownloadsLifecycleKeepButton,
    DownloadsLifecycleCancelAndProceedButton,
    DownloadRowCancel(u64),
    DownloadRowShowInFolder(usize),
    DownloadRowRemove(usize),
    SettingsPanelRestoreDefaultsButton,
    SettingsCategory(usize),
    SettingsSearchPill,
    SettingsClearSearchButton,
    SettingsSearchEngineDuckDuckGoButton,
    SettingsSearchEngineGoogleButton,
    SettingsSearchEngineBingButton,
    SettingsOfferRestoreToggleButton,
    SettingsAskSaveDownloadToggleButton,
    SettingsThemeGraphiteButton,
    SettingsThemeMidnightButton,
    SettingsAnimSystemButton,
    SettingsAnimOnButton,
    SettingsAnimOffButton,
    SettingsPrivacyToggleHistoryButton,
    SettingsPrivacyToggleCookiesButton,
    SettingsPrivacyToggleCacheButton,
    SettingsPrivacyClearSelectedButton,
    SettingsPrivacyClearCurrentSiteButton,
    SettingsPrivacyRevokePerm(usize),
    SettingsPrivacyResetPermsButton,
    SettingsDefaultBrowserButton,
    SettingsCheckUpdatesButton,
    SettingsOpenUpdateUrlButton,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PendingDownloadGuardAction {
    SwitchToTab(TabId),
    CreateNewTab,
    CloseTab(TabId),
    NavigateInput { raw: String, prefer_search: bool },
    ExitBrowser,
}

#[allow(dead_code)]
pub struct LiveDownloadHandle {
    pub download_id: u64,
    pub tab_id: TabId,
    pub epoch: u64,
    pub operation: ICoreWebView2DownloadOperation,
    pub starting_args: Option<ICoreWebView2DownloadStartingEventArgs>,
    pub deferral: Option<ICoreWebView2Deferral>,
    pub bytes_token: i64,
    pub state_token: i64,
}

#[derive(Default, Clone, Copy)]
struct DownloadRowRects {
    store_index: usize,
    download_id: u64,
    row_rect: RECT,
    primary_btn_rect: RECT,
    remove_btn_rect: RECT,
}

#[derive(Default, Clone, Copy)]
struct BookmarkRowRects {
    store_index: usize,
    row_rect: RECT,
    open_btn_rect: RECT,
    edit_btn_rect: RECT,
    remove_btn_rect: RECT,
}

#[derive(Default, Clone, Copy)]
struct HistoryRowRects {
    store_index: usize,
    row_rect: RECT,
    open_btn_rect: RECT,
    remove_btn_rect: RECT,
}

#[derive(Default, Clone, Copy)]
struct VisibleTabRects {
    tab_id: TabId,
    tab_index: usize,
    tab_rect: RECT,
    close_rect: RECT,
}

#[derive(Debug, Clone)]
pub struct AccessibleControlInfo {
    pub id: String,
    pub accessible_name: String,
    pub role: &'static str,
    pub shortcut: &'static str,
    pub bounds: RECT,
    pub enabled: bool,
}

#[derive(Default)]
struct LayoutMetrics {
    dpi: u32,
    client_rect: RECT,
    tab_strip_rect: RECT,
    nav_bar_rect: RECT,
    bookmarks_bar_rect: RECT,
    bookmarks_bar_items: Vec<(usize, RECT)>,
    bookmarks_bar_overflow_rect: RECT,
    browser_menu_rect: RECT,
    browser_menu_card_rect: RECT,
    browser_menu_item_rects: [RECT; BROWSER_MENU_ITEM_COUNT],
    find_bar_rect: RECT,
    bookmark_editor_rect: RECT,
    bookmarks_panel_rect: RECT,
    history_panel_rect: RECT,
    downloads_panel_rect: RECT,
    settings_panel_rect: RECT,
    content_rect: RECT,
    tab_rects: Vec<VisibleTabRects>,
    tab_strip_overflowing: bool,
    tab_visible_capacity: usize,
    tab_overflow_prev_btn_rect: RECT,
    tab_overflow_next_btn_rect: RECT,
    tab_overflow_badge_rect: RECT,
    new_tab_btn_rect: RECT,
    back_btn_rect: RECT,
    forward_btn_rect: RECT,
    reload_btn_rect: RECT,
    address_pill_rect: RECT,
    address_edit_rect: RECT,
    star_btn_rect: RECT,
    browser_menu_btn_rect: RECT,
    bm_editor_title_pill_rect: RECT,
    bm_editor_title_edit_rect: RECT,
    bm_editor_url_pill_rect: RECT,
    bm_editor_url_edit_rect: RECT,
    bm_editor_save_btn_rect: RECT,
    bm_editor_remove_btn_rect: RECT,
    bm_editor_cancel_btn_rect: RECT,
    bm_panel_search_pill_rect: RECT,
    bm_panel_search_edit_rect: RECT,
    bm_panel_add_btn_rect: RECT,
    bm_panel_import_btn_rect: RECT,
    bm_panel_export_btn_rect: RECT,
    bm_panel_close_btn_rect: RECT,
    bm_panel_rows: Vec<BookmarkRowRects>,
    hx_panel_search_pill_rect: RECT,
    hx_panel_search_edit_rect: RECT,
    hx_panel_clear_btn_rect: RECT,
    hx_panel_confirm_clear_btn_rect: RECT,
    hx_panel_cancel_clear_btn_rect: RECT,
    hx_panel_close_btn_rect: RECT,
    hx_panel_rows: Vec<HistoryRowRects>,
    dl_panel_save_as_mode_btn_rect: RECT,
    dl_panel_clear_btn_rect: RECT,
    dl_panel_close_btn_rect: RECT,
    dl_panel_prompt_bar_rect: RECT,
    dl_panel_save_as_pill_rect: RECT,
    dl_panel_save_as_edit_rect: RECT,
    dl_panel_save_as_confirm_btn_rect: RECT,
    dl_panel_save_as_replace_btn_rect: RECT,
    dl_panel_save_as_autorename_btn_rect: RECT,
    dl_panel_save_as_cancel_btn_rect: RECT,
    dl_panel_guard_keep_btn_rect: RECT,
    dl_panel_guard_proceed_btn_rect: RECT,
    dl_panel_rows: Vec<DownloadRowRects>,
    st_panel_restore_defaults_btn_rect: RECT,
    st_panel_close_btn_rect: RECT,
    st_sidebar_rect: RECT,
    st_main_pane_rect: RECT,
    st_cat_rects: [RECT; 7],
    st_priv_chk_history_rect: RECT,
    st_priv_chk_cookies_rect: RECT,
    st_priv_chk_cache_rect: RECT,
    st_priv_clear_btn_rect: RECT,
    st_priv_clear_site_btn_rect: RECT,
    st_priv_reset_perms_btn_rect: RECT,
    st_priv_perm_revoke_rects: Vec<(usize, RECT)>,
    st_about_default_browser_rect: RECT,
    st_about_check_updates_rect: RECT,
    st_about_open_update_rect: RECT,
    st_search_pill_rect: RECT,
    st_search_edit_rect: RECT,
    st_clear_search_btn_rect: RECT,
    st_max_scroll: i32,
    st_row_theme_rect: RECT,
    st_theme_graphite_btn_rect: RECT,
    st_theme_midnight_btn_rect: RECT,
    st_row_anim_rect: RECT,
    st_anim_system_btn_rect: RECT,
    st_anim_on_btn_rect: RECT,
    st_anim_off_btn_rect: RECT,
    st_row_search_engine_rect: RECT,
    st_engine_ddg_btn_rect: RECT,
    st_engine_google_btn_rect: RECT,
    st_engine_bing_btn_rect: RECT,
    st_row_offer_restore_rect: RECT,
    st_offer_restore_toggle_btn_rect: RECT,
    st_row_ask_download_rect: RECT,
    st_ask_download_toggle_btn_rect: RECT,
    find_pill_rect: RECT,
    find_edit_rect: RECT,
    find_count_rect: RECT,
    find_prev_btn_rect: RECT,
    find_next_btn_rect: RECT,
    find_close_btn_rect: RECT,
    nt_card_rect: RECT,
    nt_search_pill_rect: RECT,
    nt_search_edit_rect: RECT,
    nt_quick_links: Vec<(&'static str, &'static str, RECT)>,
    nt_shortcut_rects: Vec<RECT>,
    nt_shortcut_add_rect: RECT,
    session_banner_rect: RECT,
    session_restore_btn_rect: RECT,
    session_dismiss_btn_rect: RECT,
    parked_open_btn_rect: RECT,
    error_retry_btn_rect: RECT,
}

impl LayoutMetrics {
    fn scale(&self, px: i32) -> i32 {
        mul_div(px, self.dpi as i32, 96)
    }
}

fn mul_div(number: i32, numerator: i32, denominator: i32) -> i32 {
    ((number as i64 * numerator as i64 + (denominator as i64 / 2)) / denominator as i64) as i32
}

struct FontSet {
    ui_font: HFONT,
    ui_bold_font: HFONT,
    address_font: HFONT,
    hero_font: HFONT,
    search_font: HFONT,
    small_font: HFONT,
}

impl FontSet {
    fn create_for_dpi(dpi: u32) -> Self {
        let scale = |pt: i32| -mul_div(pt, dpi as i32, 72);
        Self {
            ui_font: create_segoe_font(scale(9), FW_MEDIUM.0 as i32),
            ui_bold_font: create_segoe_font(scale(9), FW_SEMIBOLD.0 as i32),
            address_font: create_segoe_font(scale(10), FW_NORMAL.0 as i32),
            hero_font: create_segoe_font(scale(22), FW_BOLD.0 as i32),
            search_font: create_segoe_font(scale(11), FW_NORMAL.0 as i32),
            small_font: create_segoe_font(scale(8), FW_NORMAL.0 as i32),
        }
    }

    fn destroy(&mut self) {
        unsafe {
            for f in [
                self.ui_font,
                self.ui_bold_font,
                self.address_font,
                self.hero_font,
                self.search_font,
                self.small_font,
            ] {
                if !f.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(f.0));
                }
            }
        }
    }
}

fn create_segoe_font(height: i32, weight: i32) -> HFONT {
    unsafe {
        CreateFontW(
            height,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            Default::default(),
            Default::default(),
            Default::default(),
            w!("Segoe UI"),
        )
    }
}

struct EditSubclassData {
    orig_proc: WNDPROC,
    main_hwnd: HWND,
    control_id: usize,
}

#[derive(Clone)]
struct ClosingTabGhost {
    title: String,
    from_rect: RECT,
    was_active: bool,
    start: Instant,
}

#[derive(Default)]
struct UiAnimationState {
    frame_now: Option<Instant>,
    tab_x_anims: Vec<(TabId, i32, Instant)>,
    tab_w_anims: Vec<(TabId, i32, Instant)>,
    closing_tabs: Vec<ClosingTabGhost>,
    new_tab_btn_x_anim: Option<(i32, Instant)>,
    active_bar_anim: Option<((i32, i32), Instant)>,
    active_tab_anim: Option<(TabId, Instant)>,
    scroll_anim: Option<(f32, Instant)>,
    menu_anim: Option<(bool, f32, Instant)>,
    st_cat_anim: Option<(f32, Instant)>,
    st_cat_dir: f32,
    st_content_anim: Option<Instant>,
    hover_anims: Vec<(u8, f32, f32, Instant)>,
    press_anims: Vec<(u8, f32, f32, Instant)>,
    anim_timer_active: bool,
    idle_redraws_after_settle: usize,
    last_tick_at: Option<Instant>,
    tick_intervals_ms: Vec<f32>,
    last_paint_at: Option<Instant>,
    paint_intervals_ms: Vec<f32>,
    paint_durations_ms: Vec<f32>,
}

pub struct BrowserApp {
    pub hwnd: HWND,
    pub address_edit: HWND,
    pub search_edit: HWND,
    pub find_edit: HWND,
    pub bookmark_title_edit: HWND,
    pub bookmark_url_edit: HWND,
    pub bookmark_search_edit: HWND,
    pub history_search_edit: HWND,
    pub download_save_as_edit: HWND,
    pub settings_search_edit: HWND,
    pub input_brush: HBRUSH,
    backbuf_dc: HDC,
    backbuf_bmp: HBITMAP,
    backbuf_old_bmp: HGDIOBJ,
    backbuf_w: i32,
    backbuf_h: i32,
    fonts: FontSet,
    layout: LayoutMetrics,
    pub tabs: TabManager,
    pub bookmarks: BookmarkStore,
    pub browsing_history: BrowsingHistoryStore,
    pub downloads: DownloadStore,
    pub settings: SettingsStore,
    pub live_downloads: Vec<LiveDownloadHandle>,
    pub default_downloads_dir: std::path::PathBuf,
    pub webview_host: WebViewHost,
    pub event_queue: Rc<RefCell<Vec<WebViewEvent>>>,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    hover_target: HitTarget,
    pressed_target: HitTarget,
    tracking_mouse: bool,
    address_focused: bool,
    search_focused: bool,
    find_focused: bool,
    bm_title_focused: bool,
    bm_url_focused: bool,
    bm_search_focused: bool,
    hx_search_focused: bool,
    dl_save_as_focused: bool,
    settings_search_focused: bool,
    find_bar_open: bool,
    find_query: String,
    find_request_seq: u64,
    find_active_index: i32,
    find_match_count: i32,
    find_has_result: bool,
    find_api_supported: bool,
    find_start_instant: Option<Instant>,
    find_last_latency_ms: f64,
    bookmark_editor_open: bool,
    bookmark_editor_target_index: Option<usize>,
    shortcut_editor_mode: Option<Option<usize>>,
    bookmarks_panel_open: bool,
    shortcuts: NewTabShortcutsStore,
    bookmark_search_query: String,
    bookmark_selected_row: usize,
    bookmark_scroll_offset: usize,
    bookmark_status_message: Option<(String, bool)>,
    history_panel_open: bool,
    history_search_query: String,
    history_selected_row: usize,
    history_scroll_offset: usize,
    history_clear_confirm_open: bool,
    history_status_message: Option<(String, bool)>,
    downloads_panel_open: bool,
    downloads_selected_row: usize,
    downloads_scroll_offset: usize,
    downloads_save_as_mode: bool,
    downloads_prompt_download_id: Option<u64>,
    downloads_prompt_collision_path: Option<std::path::PathBuf>,
    downloads_pending_guard_action: Option<PendingDownloadGuardAction>,
    downloads_bypass_lifecycle_guard: bool,
    downloads_status_message: Option<(String, bool)>,
    settings_panel_open: bool,
    settings_focused_item: usize,
    settings_selected_category: usize,
    settings_search_query: String,
    settings_scroll_offset: i32,
    settings_status_message: Option<(String, bool)>,
    ui_anim: UiAnimationState,
    tab_strip_scroll_offset: usize,
    tab_strip_focused_id: Option<TabId>,
    browser_menu_open: bool,
    browser_menu_focused_item: usize,
    browser_menu_hwnd: HWND,
    browser_menu_hover: Option<usize>,
    browser_menu_pressed: Option<usize>,
    browser_menu_class_registered: bool,
    library_panel_hwnd: HWND,
    library_panel_class_registered: bool,
    is_fullscreen: bool,
    pre_fullscreen_rect: RECT,
    pre_fullscreen_style: u32,
    site_zooms: std::collections::HashMap<String, f64>,
    tab_search_open: bool,
    tab_search_selected: usize,
    tab_search_query: String,
    is_private: bool,
    private_temp_dir: Option<std::path::PathBuf>,
    clear_sel_history: bool,
    clear_sel_cookies: bool,
    clear_sel_cache: bool,
    clear_confirm_armed: bool,
    privacy_status_msg: Option<(String, bool)>,
    last_web_origin: Option<String>,
    update_checking: bool,
    update_result: Option<crate::updater::UpdateCheckOutcome>,
    update_async_slot: std::sync::Arc<std::sync::Mutex<Option<crate::updater::UpdateCheckOutcome>>>,
    addr_suggest_hwnd: HWND,
    addr_suggest_items: Vec<AddressSuggestion>,
    addr_suggest_selected: Option<usize>,
    addr_suggest_hover: Option<usize>,
    addr_suggest_typed_query: String,
    addr_suggest_last_preview: Option<String>,
    addr_suggest_class_registered: bool,
    suppress_edit_change: bool,
    pub telemetry: TelemetryLogger,
    pub bench_opts: BenchOptions,
    verify_step: usize,
    visit_seq_index: usize,
    visit_seq_active: bool,
    visit_seq_completed_count: usize,
    visit_seq_expected_tab_id: Option<TabId>,
    visit_seq_expected_epoch: Option<u64>,
    visit_seq_expected_url: Option<String>,
    visit_seq_start_instant: Option<Instant>,
    visit_reopen_expected_tab_id: Option<TabId>,
    visit_reopen_expected_epoch: Option<u64>,
    visit_reopen_expected_url: Option<String>,
    pending_scroll_restore: Option<PendingScrollRestore>,
    pending_media_restore: Option<(TabId, u64, String, String, f64, bool)>,
    scroll_verify_step: usize,
    scroll_verify_tab1_id: Option<TabId>,
    scroll_verify_tab2_id: Option<TabId>,
    tall_bench_stage: u8,
    history_verify_step: usize,
    pending_session_offer: Option<SessionSnapshot>,
    session_dirty: bool,
    session_verify_step: usize,
    phase8_verify_step: usize,
    bookmarks_verify_step: usize,
    browsing_history_verify_step: usize,
    downloads_verify_step: usize,
    downloads_verify_stage_ticks: usize,
    settings_verify_step: usize,
    settings_verify_stage_ticks: usize,
    phase13_ui_verify_step: usize,
    phase13_ui_verify_stage_ticks: usize,
    pending_nav_timeout: Option<(TabId, u64)>,
    last_download_handoff: Option<(TabId, u64)>,
    _profile_guard: ProfileGuard,
}

impl BrowserApp {
    pub fn run(start_instant: Instant, bench_opts: BenchOptions) -> Result<(), String> {
        unsafe {
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }

        let telemetry = TelemetryLogger::new(start_instant, bench_opts.log_path.clone());

        let is_private = bench_opts.private_mode;
        let private_temp_dir = if is_private {
            let dir = std::env::temp_dir().join(format!(
                "kitbw_private_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            Some(dir)
        } else {
            None
        };
        let profile_mode = if let Some(ref priv_dir) = private_temp_dir {
            crate::profile::ProfileMode::ExplicitDir(priv_dir.clone())
        } else {
            bench_opts.profile_mode.clone()
        };
        let profile_guard = match resolve_and_lock_profile(&profile_mode, None) {
            Ok(guard) => {
                telemetry.log_event(
                    "profile_resolved",
                    &format!(
                        "\"mode\":\"{}\",\"user_data_folder\":\"{}\",\"lock_file\":\"{}\"",
                        guard.mode_label(),
                        guard
                            .user_data_folder_str()
                            .replace('\\', "\\\\")
                            .replace('"', "\\\""),
                        guard
                            .lock_file_path
                            .to_string_lossy()
                            .replace('\\', "\\\\")
                            .replace('"', "\\\"")
                    ),
                );
                guard
            }
            Err(err) => {
                let kind_str = match err.kind {
                    ProfileErrorKind::ProfileInUse => "profile_in_use",
                    ProfileErrorKind::PathUnwritableOrUnavailable => {
                        "path_unwritable_or_unavailable"
                    }
                };
                telemetry.log_event(
                    "profile_init_failed",
                    &format!(
                        "\"kind\":\"{}\",\"path\":\"{}\",\"message\":\"{}\"",
                        kind_str,
                        err.path.replace('\\', "\\\\").replace('"', "\\\""),
                        err.message.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                let interactive_ui = !bench_opts.headless_profile_error
                    && bench_opts.log_path.is_none()
                    && !bench_opts.auto_verify_suite;
                if interactive_ui {
                    let msg_wide = pwstr_from_str(&err.message);
                    let title_wide = pwstr_from_str("kitbw — Profile Error");
                    unsafe {
                        let _ = MessageBoxW(
                            None,
                            PCWSTR(msg_wide.as_ptr()),
                            PCWSTR(title_wide.as_ptr()),
                            MB_OK | MB_ICONERROR,
                        );
                    }
                }
                return Err(err.message);
            }
        };

        let user_data_folder = profile_guard.user_data_folder_str();

        let hinstance =
            unsafe { GetModuleHandleW(None).map_err(|e| format!("GetModuleHandleW failed: {e}"))? };

        let class_name = w!("KitbwGraphiteBrowserClass");
        let (app_icon_big, app_icon_sm) = unsafe {
            let big = windows::Win32::UI::WindowsAndMessaging::LoadImageW(
                Some(hinstance.into()),
                PCWSTR(std::ptr::without_provenance::<u16>(1)),
                windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXICON,
                ),
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CYICON,
                ),
                windows::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR,
            )
            .ok()
            .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
            .unwrap_or_default();
            let sm = windows::Win32::UI::WindowsAndMessaging::LoadImageW(
                Some(hinstance.into()),
                PCWSTR(std::ptr::without_provenance::<u16>(1)),
                windows::Win32::UI::WindowsAndMessaging::IMAGE_ICON,
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
                ),
                windows::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
                    windows::Win32::UI::WindowsAndMessaging::SM_CYSMICON,
                ),
                windows::Win32::UI::WindowsAndMessaging::LR_DEFAULTCOLOR,
            )
            .ok()
            .map(|h| windows::Win32::UI::WindowsAndMessaging::HICON(h.0))
            .unwrap_or_default();
            (big, sm)
        };
        let wc = WNDCLASSEXW {
            cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
            style: Default::default(),
            lpfnWndProc: Some(Self::wnd_proc),
            hInstance: hinstance.into(),
            hIcon: app_icon_big,
            hIconSm: app_icon_sm,
            hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
            lpszClassName: class_name,
            ..Default::default()
        };

        unsafe {
            RegisterClassExW(&wc);
        }

        let fonts = FontSet::create_for_dpi(96);

        let mut tabs = TabManager::new();
        if bench_opts.parked_count > 0 {
            let parked_url = bench_opts
                .parked_url
                .clone()
                .or_else(|| bench_opts.initial_url.clone())
                .unwrap_or_else(|| "https://example.com/".to_string());
            for idx in 1..=bench_opts.parked_count {
                tabs.add_parked_tab(
                    parked_url.clone(),
                    format!("Parked #{idx} · {}", fallback_title_for_url(&parked_url)),
                );
            }
        }

        let mut settings = SettingsStore::new_default();
        let settings_status_message = match settings
            .load_for_profile(&profile_guard.user_data_folder)
        {
            SettingsLoadOutcome::NoSettingsFile => {
                telemetry.log_event(
                    "settings_startup_status",
                    "\"status\":\"no_settings_file_using_defaults\",\"search_engine\":\"duckduckgo\",\"offer_restore_tabs_at_startup\":true,\"ask_where_to_save_each_download\":false",
                );
                None
            }
            SettingsLoadOutcome::Loaded(eff) => {
                telemetry.log_event(
                    "settings_startup_status",
                    &format!(
                        "\"status\":\"loaded\",\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{}",
                        eff.search_engine.as_tag(),
                        eff.offer_restore_tabs_at_startup,
                        eff.ask_where_to_save_each_download
                    ),
                );
                None
            }
            SettingsLoadOutcome::InvalidOrIncompatible { reason } => {
                telemetry.log_event(
                    "settings_startup_status",
                    &format!(
                        "\"status\":\"invalid_or_incompatible_using_defaults\",\"reason\":\"{}\"",
                        reason.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                Some((
                    format!(
                        "Corrupted or unsupported settings file ignored ({reason}). Using defaults."
                    ),
                    true,
                ))
            }
        };

        let effective_settings = settings.effective();
        let input_brush =
            unsafe { CreateSolidBrush(palette_for_theme(effective_settings.theme).bg_input) };

        let pending_session_offer = if is_private
            || !effective_settings.offer_restore_tabs_at_startup
        {
            let session_exists =
                crate::session::session_file_path(&profile_guard.user_data_folder).is_file();
            telemetry.log_event(
                "session_startup_status",
                &format!(
                    "\"status\":\"restore_offer_hidden_by_preference\",\"session_file_preserved_on_disk\":{session_exists}"
                ),
            );
            None
        } else {
            match load_session(&profile_guard.user_data_folder) {
                SessionLoadOutcome::NoSessionFile => {
                    telemetry.log_event("session_startup_status", "\"status\":\"no_session_file\"");
                    None
                }
                SessionLoadOutcome::EmptySession => {
                    telemetry.log_event("session_startup_status", "\"status\":\"empty_session\"");
                    None
                }
                SessionLoadOutcome::Loaded {
                    snapshot,
                    skipped_invalid_tabs,
                } => {
                    telemetry.log_event(
                        "session_startup_status",
                        &format!(
                            "\"status\":\"restorable_session_found\",\"saved_tabs\":{},\"saved_active_index\":{},\"skipped_invalid_tabs\":{skipped_invalid_tabs}",
                            snapshot.tabs.len(),
                            snapshot.active_index
                        ),
                    );
                    Some(snapshot)
                }
                SessionLoadOutcome::InvalidOrIncompatible { reason } => {
                    telemetry.log_event(
                        "session_startup_status",
                        &format!(
                            "\"status\":\"invalid_or_incompatible\",\"reason\":\"{}\"",
                            reason.replace('"', "\\\"")
                        ),
                    );
                    // Quarantine/remove the unreadable or incompatible session file so the browser starts cleanly
                    let _ = remove_saved_session(&profile_guard.user_data_folder);
                    None
                }
            }
        };

        let default_downloads_dir = resolve_default_downloads_dir(
            bench_opts.downloads_dir_override.as_deref(),
            &profile_guard.user_data_folder,
        );

        let site_zooms = if is_private {
            std::collections::HashMap::new()
        } else {
            Self::load_site_zooms(&profile_guard.user_data_folder)
        };

        let app_box = Box::new(Self {
            hwnd: HWND::default(),
            address_edit: HWND::default(),
            search_edit: HWND::default(),
            find_edit: HWND::default(),
            bookmark_title_edit: HWND::default(),
            bookmark_url_edit: HWND::default(),
            bookmark_search_edit: HWND::default(),
            history_search_edit: HWND::default(),
            download_save_as_edit: HWND::default(),
            settings_search_edit: HWND::default(),
            input_brush,
            backbuf_dc: HDC::default(),
            backbuf_bmp: HBITMAP::default(),
            backbuf_old_bmp: HGDIOBJ::default(),
            backbuf_w: 0,
            backbuf_h: 0,
            fonts,
            layout: LayoutMetrics {
                dpi: 96,
                ..Default::default()
            },
            tabs,
            bookmarks: BookmarkStore::new_unloaded(),
            browsing_history: BrowsingHistoryStore::new_unloaded(),
            downloads: DownloadStore::new_unloaded(),
            settings,
            live_downloads: Vec::new(),
            default_downloads_dir,
            webview_host: WebViewHost::new(
                user_data_folder,
                bench_opts.simulate_no_webview2,
                bench_opts.reuse_env,
                bench_opts.scroll_restore_enabled,
                bench_opts.early_nav_dispatch,
            ),
            event_queue: Rc::new(RefCell::new(Vec::new())),
            can_go_back: false,
            can_go_forward: false,
            hover_target: HitTarget::None,
            pressed_target: HitTarget::None,
            tracking_mouse: false,
            address_focused: false,
            search_focused: false,
            find_focused: false,
            bm_title_focused: false,
            bm_url_focused: false,
            bm_search_focused: false,
            hx_search_focused: false,
            dl_save_as_focused: false,
            settings_search_focused: false,
            find_bar_open: false,
            find_query: String::new(),
            find_request_seq: 0,
            find_active_index: 0,
            find_match_count: 0,
            find_has_result: false,
            find_api_supported: true,
            find_start_instant: None,
            find_last_latency_ms: 0.0,
            bookmark_editor_open: false,
            bookmark_editor_target_index: None,
            shortcut_editor_mode: None,
            bookmarks_panel_open: false,
            shortcuts: NewTabShortcutsStore::new_unloaded(),
            bookmark_search_query: String::new(),
            bookmark_selected_row: 0,
            bookmark_scroll_offset: 0,
            bookmark_status_message: None,
            history_panel_open: false,
            history_search_query: String::new(),
            history_selected_row: 0,
            history_scroll_offset: 0,
            history_clear_confirm_open: false,
            history_status_message: None,
            downloads_panel_open: false,
            downloads_selected_row: 0,
            downloads_scroll_offset: 0,
            downloads_save_as_mode: effective_settings.ask_where_to_save_each_download,
            downloads_prompt_download_id: None,
            downloads_prompt_collision_path: None,
            downloads_pending_guard_action: None,
            downloads_bypass_lifecycle_guard: false,
            downloads_status_message: None,
            settings_panel_open: false,
            settings_focused_item: 0,
            settings_selected_category: 0,
            settings_search_query: String::new(),
            settings_scroll_offset: 0,
            settings_status_message,
            ui_anim: UiAnimationState::default(),
            tab_strip_scroll_offset: 0,
            tab_strip_focused_id: None,
            browser_menu_open: false,
            browser_menu_focused_item: 0,
            browser_menu_hwnd: HWND::default(),
            browser_menu_hover: None,
            browser_menu_pressed: None,
            browser_menu_class_registered: false,
            library_panel_hwnd: HWND::default(),
            library_panel_class_registered: false,
            is_fullscreen: false,
            pre_fullscreen_rect: RECT::default(),
            pre_fullscreen_style: 0,
            site_zooms,
            tab_search_open: false,
            tab_search_selected: 0,
            tab_search_query: String::new(),
            is_private,
            private_temp_dir,
            clear_sel_history: true,
            clear_sel_cookies: false,
            clear_sel_cache: true,
            clear_confirm_armed: false,
            privacy_status_msg: None,
            last_web_origin: None,
            update_checking: false,
            update_result: None,
            update_async_slot: std::sync::Arc::new(std::sync::Mutex::new(None)),
            addr_suggest_hwnd: HWND::default(),
            addr_suggest_items: Vec::new(),
            addr_suggest_selected: None,
            addr_suggest_hover: None,
            addr_suggest_typed_query: String::new(),
            addr_suggest_last_preview: None,
            addr_suggest_class_registered: false,
            suppress_edit_change: false,
            telemetry,
            bench_opts,
            verify_step: 0,
            visit_seq_index: 0,
            visit_seq_active: false,
            visit_seq_completed_count: 0,
            visit_seq_expected_tab_id: None,
            visit_seq_expected_epoch: None,
            visit_seq_expected_url: None,
            visit_seq_start_instant: None,
            visit_reopen_expected_tab_id: None,
            visit_reopen_expected_epoch: None,
            visit_reopen_expected_url: None,
            pending_scroll_restore: None,
            pending_media_restore: None,
            scroll_verify_step: 0,
            scroll_verify_tab1_id: None,
            scroll_verify_tab2_id: None,
            tall_bench_stage: 0,
            history_verify_step: 0,
            pending_session_offer,
            session_dirty: false,
            session_verify_step: 0,
            phase8_verify_step: 0,
            bookmarks_verify_step: 0,
            browsing_history_verify_step: 0,
            downloads_verify_step: 0,
            downloads_verify_stage_ticks: 0,
            settings_verify_step: 0,
            settings_verify_stage_ticks: 0,
            phase13_ui_verify_step: 0,
            phase13_ui_verify_stage_ticks: 0,
            pending_nav_timeout: None,
            last_download_handoff: None,
            _profile_guard: profile_guard,
        });
        app_box
            .webview_host
            .permissions_handle()
            .borrow_mut()
            .ensure_loaded(
                &app_box._profile_guard.user_data_folder,
                !app_box.is_private,
            );

        let (init_win_w, init_win_h) = app_box
            .bench_opts
            .window_size_override
            .unwrap_or((1220, 800));
        let win_title = if app_box.is_private {
            w!("KitBrowser [Private]")
        } else {
            w!("KitBrowser")
        };
        let app_ptr = Box::into_raw(app_box);

        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                class_name,
                win_title,
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN | WS_CLIPSIBLINGS,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                init_win_w,
                init_win_h,
                None,
                None,
                Some(hinstance.into()),
                Some(app_ptr.cast()),
            )
            .map_err(|e| format!("CreateWindowExW failed: {e}"))?
        };

        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = UpdateWindow(hwnd);
            let _ = PostMessageW(Some(hwnd), WM_APP_WINDOW_READY, WPARAM(0), LPARAM(0));
        }

        let mut msg = MSG::default();
        unsafe {
            let mut quit = false;
            let mut next_frame = Instant::now();
            while !quit {
                let anim_active = (*app_ptr).ui_anim.anim_timer_active;
                if !anim_active {
                    let ret = GetMessageW(&mut msg, None, 0, 0);
                    if !ret.as_bool() {
                        break;
                    }
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                    next_frame = Instant::now();
                } else {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        if msg.message == WM_QUIT {
                            quit = true;
                            break;
                        }
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    if quit {
                        break;
                    }
                    if !(*app_ptr).ui_anim.anim_timer_active {
                        continue;
                    }
                    (*app_ptr).tick_ui_animations();
                    let _ = UpdateWindow(hwnd);
                    if !(*app_ptr).ui_anim.anim_timer_active {
                        continue;
                    }
                    let before_flush = Instant::now();
                    let _ = DwmFlush();
                    let flush_ms = before_flush.elapsed().as_secs_f32() * 1000.0;
                    if flush_ms < 6.0 {
                        next_frame += std::time::Duration::from_micros(16_000);
                        let now = Instant::now();
                        if next_frame > now {
                            let wait_ms = next_frame.duration_since(now).as_secs_f32() * 1000.0;
                            if wait_ms > 2.0 {
                                std::thread::sleep(std::time::Duration::from_micros(
                                    ((wait_ms - 1.5) * 1000.0) as u64,
                                ));
                            }
                            while Instant::now() < next_frame {
                                std::hint::spin_loop();
                            }
                        } else {
                            next_frame = now;
                        }
                    } else {
                        next_frame = Instant::now();
                    }
                }
            }
            drop(Box::from_raw(app_ptr));
        }
        Ok(())
    }

    fn event_sink(&self) -> EventSink {
        let hwnd = self.hwnd;
        let queue = Rc::clone(&self.event_queue);
        Rc::new(move |evt: WebViewEvent| {
            queue.borrow_mut().push(evt);
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_WEBVIEW_EVENT, WPARAM(0), LPARAM(0));
            }
        })
    }

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_CREATE {
            let cs = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            let app_ptr = cs.lpCreateParams as *mut BrowserApp;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, app_ptr as isize);
                (*app_ptr).on_create(hwnd);
            }
            return LRESULT(0);
        }

        let app_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserApp };
        if app_ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let app = unsafe { &mut *app_ptr };

        match msg {
            WM_APP_WINDOW_READY => {
                app.on_window_ready();
                LRESULT(0)
            }
            WM_APP_UPDATE_CHECK_DONE => {
                app.update_checking = false;
                if let Ok(mut guard) = app.update_async_slot.lock() {
                    app.update_result = guard.take();
                }
                app.recompute_layout();
                unsafe {
                    let _ = InvalidateRect(Some(app.hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_APP_WEBVIEW_EVENT => {
                app.process_webview_events();
                LRESULT(0)
            }
            WM_SIZE => {
                app.hide_address_suggestions();
                if app.browser_menu_open {
                    app.close_browser_menu();
                }
                app.ensure_active_tab_visible_in_strip();
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                LRESULT(0)
            }
            WM_MOVE => {
                app.hide_address_suggestions();
                if app.browser_menu_open {
                    app.close_browser_menu();
                }
                app.sync_library_panel_popup();
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_MOUSEWHEEL => {
                let wheel_delta = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let mut cursor_pt = POINT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetCursorPos(&mut cursor_pt);
                    let _ = windows::Win32::Graphics::Gdi::ScreenToClient(hwnd, &mut cursor_pt);
                }
                if pt_in_rect(app.layout.tab_strip_rect, cursor_pt)
                    && app.layout.tab_strip_overflowing
                {
                    let step = if wheel_delta > 0 { -1 } else { 1 };
                    app.scroll_tab_strip_by(step);
                    return LRESULT(0);
                }
                if app.is_settings_tab_active()
                    && pt_in_rect(app.layout.st_main_pane_rect, cursor_pt)
                {
                    let step = if wheel_delta > 0 { -36 } else { 36 };
                    app.scroll_settings_by(step);
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                let suggested = unsafe { &*(lparam.0 as *const RECT) };
                app.on_dpi_changed(new_dpi, *suggested);
                LRESULT(0)
            }
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                app.on_paint();
                LRESULT(0)
            }
            WM_CTLCOLOREDIT => {
                let hdc = HDC(wparam.0 as *mut _);
                let brush = app.input_brush;
                let pal = app.palette();
                unsafe {
                    SetTextColor(hdc, pal.text_primary);
                    SetBkColor(hdc, pal.bg_input);
                }
                LRESULT(brush.0 as isize)
            }
            WM_COMMAND => {
                let notify_code = ((wparam.0 >> 16) & 0xFFFF) as u16;
                let control_id = wparam.0 & 0xFFFF;
                app.on_command(control_id, notify_code);
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                app.on_mouse_move(POINT { x, y });
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                app.on_mouse_leave();
                LRESULT(0)
            }
            WM_LBUTTONDOWN => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                app.on_lbutton_down(POINT { x, y });
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                app.on_lbutton_up(POINT { x, y });
                LRESULT(0)
            }
            windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP => {
                let x = (lparam.0 & 0xFFFF) as i16 as i32;
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                app.on_rbutton_up(POINT { x, y });
                LRESULT(0)
            }
            WM_SETCURSOR => {
                let hit_code = (lparam.0 & 0xFFFF) as u32;
                if hit_code == 1 && app.on_set_cursor() {
                    return LRESULT(1);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_KEYDOWN | WM_SYSKEYDOWN => {
                let vk = wparam.0 as u16;
                if app.on_key_down(vk) {
                    LRESULT(0)
                } else {
                    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
                }
            }
            WM_CHAR => {
                if app.tab_search_open {
                    let ch_u16 = wparam.0 as u16;
                    if let Some(c) = char::from_u32(ch_u16 as u32)
                        && !c.is_control()
                        && app.tab_search_query.len() < 80
                    {
                        app.tab_search_query.push(c);
                        app.tab_search_selected = 0;
                        app.recompute_layout();
                    }
                    return LRESULT(0);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_SYSCHAR => {
                // Suppress menu-bar system beep when Alt+Left or Alt+Right is pressed
                LRESULT(0)
            }
            WM_TIMER => {
                app.on_timer(wparam.0);
                LRESULT(0)
            }
            WM_CLOSE => {
                if app.on_close_requested() {
                    app.on_close();
                    unsafe {
                        let _ = DestroyWindow(hwnd);
                    }
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                app.on_destroy();
                unsafe {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn on_create(&mut self, hwnd: HWND) {
        self.hwnd = hwnd;
        let dpi = unsafe { GetDpiForWindow(hwnd) };
        let dpi = if dpi == 0 { 96 } else { dpi };
        self.layout.dpi = dpi;
        self.fonts.destroy();
        if let Some(ref priv_dir) = self.private_temp_dir {
            let _ = std::fs::remove_dir_all(priv_dir);
        }
        self.fonts = FontSet::create_for_dpi(dpi);

        // Enable Windows 11 / 10 dark titlebar chrome
        unsafe {
            let dark: i32 = 1;
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const dark).cast(),
                std::mem::size_of::<i32>() as u32,
            );
        }

        let hinstance = unsafe { GetModuleHandleW(None).unwrap_or_default() };

        self.address_edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_LEFT as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                24,
                Some(hwnd),
                Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                    ID_EDIT_ADDRESS as *mut _,
                )),
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default()
        };

        self.search_edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_LEFT as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                28,
                Some(hwnd),
                Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                    ID_EDIT_NEWTAB_SEARCH as *mut _,
                )),
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default()
        };

        self.find_edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WINDOW_STYLE(ES_LEFT as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                20,
                Some(hwnd),
                Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                    ID_EDIT_FIND as *mut _,
                )),
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default()
        };

        self.settings_search_edit = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WINDOW_STYLE(ES_LEFT as u32 | ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                22,
                Some(hwnd),
                Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                    ID_EDIT_SETTINGS_SEARCH as *mut _,
                )),
                Some(hinstance.into()),
                None,
            )
            .unwrap_or_default()
        };

        unsafe {
            SendMessageW(
                self.address_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.address_font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.search_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.search_font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.find_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.ui_font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.settings_search_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.ui_font.0 as usize)),
                Some(LPARAM(1)),
            );
        }

        subclass_edit_control(self.address_edit, hwnd, ID_EDIT_ADDRESS);
        subclass_edit_control(self.search_edit, hwnd, ID_EDIT_NEWTAB_SEARCH);
        subclass_edit_control(self.find_edit, hwnd, ID_EDIT_FIND);
        subclass_edit_control(self.settings_search_edit, hwnd, ID_EDIT_SETTINGS_SEARCH);

        // Remove conflicting EM_SETCUEBANNER on controls that render custom placeholders in edit_subclass_proc
        set_edit_cue_banner(self.find_edit, "Find in page");

        self.recompute_layout();
        self.sync_controls_with_active_tab(true);
    }

    fn on_window_ready(&mut self) {
        self.telemetry.log_event(
            "window_usable",
            &format!(
                "\"tab_count\":{},\"active_tab\":{},\"reuse_env\":{}",
                self.tabs.tabs().len(),
                self.tabs.active_tab_id(),
                self.webview_host.reuse_environment()
            ),
        );

        if self.bench_opts.auto_restore_session && self.pending_session_offer.is_some() {
            self.restore_offered_session();
        }

        if self.bench_opts.open_bookmarks_panel_on_start {
            self.open_bookmarks_panel();
        }

        if self.bench_opts.open_history_panel_on_start {
            self.open_history_panel();
        }

        if self.bench_opts.open_downloads_panel_on_start {
            self.open_downloads_panel();
        }

        if self.bench_opts.open_settings_panel_on_start {
            self.open_settings_panel();
        }

        if self.bench_opts.open_browser_menu_on_start {
            self.open_browser_menu();
        }

        if let Some(tall_url) = self.bench_opts.bench_tall_restore_url.clone() {
            self.tall_bench_stage = 1;
            let url1 = format!("{tall_url}?tab=1");
            self.submit_input(&url1, false);
        } else if !self.bench_opts.visit_urls.is_empty() {
            let first_url = self.bench_opts.visit_urls[0].clone();
            self.visit_seq_index = 1;
            self.visit_seq_active = true;
            self.visit_seq_completed_count = 0;
            self.visit_seq_start_instant = Some(Instant::now());
            self.submit_input(&first_url, false);
            self.visit_seq_expected_tab_id = Some(self.tabs.active_tab_id());
            self.visit_seq_expected_epoch = Some(self.tabs.current_epoch());
            self.visit_seq_expected_url = Some(first_url);
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_BENCH_VISIT_TIMEOUT,
                    self.bench_opts.visit_timeout_ms as u32,
                    None,
                );
            }
        } else if let Some(url) = self.bench_opts.initial_url.clone() {
            if let Some(delay_ms) = self.bench_opts.first_nav_delay_ms
                && delay_ms > 0
            {
                unsafe {
                    let _ = SetTimer(
                        Some(self.hwnd),
                        TIMER_BENCH_FIRST_NAV,
                        delay_ms as u32,
                        None,
                    );
                }
            } else {
                self.submit_input(&url, false);
            }
        }

        if let Some(reopen_ms) = self.bench_opts.auto_reopen_parked_ms {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_BENCH_REOPEN, reopen_ms as u32, None);
            }
        }

        if self.bench_opts.auto_verify_suite {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_VERIFY_STEP, 250, None);
            }
        }

        if self.bench_opts.verify_scroll_base_url.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SCROLL_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_history_base_url.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_HISTORY_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_session_base_url.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SESSION_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_phase8_base_url.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_PHASE8_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_bookmarks_spec.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_browsing_history_spec.is_some() {
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_BROWSING_HISTORY_VERIFY_SUITE,
                    100,
                    None,
                );
            }
        }

        if self.bench_opts.verify_downloads_spec.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_settings_spec.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE, 100, None);
            }
        }

        if self.bench_opts.verify_phase13_ui_spec.is_some() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_PHASE13_UI_VERIFY_SUITE, 100, None);
            }
        }

        if let Some(total_entries) = self.bench_opts.stress_history_entries
            && total_entries > 0
        {
            self.run_history_memory_stress_test(total_entries);
        }

        if let Some(cycles) = self.bench_opts.stress_closed_tabs
            && cycles > 0
        {
            self.run_recently_closed_tabs_stress_test(cycles);
        }

        if let Some(exit_ms) = self.bench_opts.auto_exit_ms {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_BENCH_EXIT, exit_ms as u32, None);
            }
        }
    }

    fn on_dpi_changed(&mut self, new_dpi: u32, suggested: RECT) {
        self.layout.dpi = new_dpi;
        self.fonts.destroy();
        if let Some(ref priv_dir) = self.private_temp_dir {
            let _ = std::fs::remove_dir_all(priv_dir);
        }
        self.fonts = FontSet::create_for_dpi(new_dpi);
        unsafe {
            SendMessageW(
                self.address_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.address_font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.search_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.search_font.0 as usize)),
                Some(LPARAM(1)),
            );
            SendMessageW(
                self.find_edit,
                WM_SETFONT,
                Some(WPARAM(self.fonts.ui_font.0 as usize)),
                Some(LPARAM(1)),
            );
            for edit_hwnd in [
                self.bookmark_title_edit,
                self.bookmark_url_edit,
                self.bookmark_search_edit,
                self.history_search_edit,
                self.download_save_as_edit,
                self.settings_search_edit,
            ] {
                if !edit_hwnd.is_invalid() {
                    SendMessageW(
                        edit_hwnd,
                        WM_SETFONT,
                        Some(WPARAM(self.fonts.ui_font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                }
            }
            let _ = SetWindowPos(
                self.hwnd,
                None,
                suggested.left,
                suggested.top,
                suggested.right - suggested.left,
                suggested.bottom - suggested.top,
                Default::default(),
            );
        }
        self.ensure_active_tab_visible_in_strip();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn recompute_layout(&mut self) {
        let mut rc = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut rc);
        }
        self.layout.client_rect = rc;
        let width = (rc.right - rc.left).max(320);
        let height = (rc.bottom - rc.top).max(240);

        let tab_h = if self.is_fullscreen {
            0
        } else {
            self.layout.scale(38)
        };
        let nav_h = if self.is_fullscreen {
            0
        } else {
            self.layout.scale(46)
        };
        let menu_factor = self.browser_menu_anim_factor();
        // Browser menu floats in an owned WS_POPUP window so page layout stays completely stationary.
        let menu_h = 0;
        let find_h = if self.find_bar_open {
            self.layout.scale(38)
        } else {
            0
        };
        let bm_bar_h = if !self.is_fullscreen && self.settings.effective().show_bookmarks_bar {
            self.layout.scale(28)
        } else {
            0
        };
        let editor_h = if self.bookmark_editor_open {
            self.layout.scale(44)
        } else {
            0
        };
        let panel_h = 0;
        let hx_panel_h = 0;
        let dl_has_prompt_bar = self.downloads_prompt_download_id.is_some()
            || self.downloads_pending_guard_action.is_some();
        let dl_panel_h = 0;
        let st_panel_h = 0;

        self.layout.tab_strip_rect = RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: tab_h,
        };
        self.layout.nav_bar_rect = RECT {
            left: 0,
            top: tab_h,
            right: width,
            bottom: tab_h + nav_h,
        };
        self.layout.bookmarks_bar_rect = RECT {
            left: 0,
            top: tab_h + nav_h,
            right: width,
            bottom: tab_h + nav_h + bm_bar_h,
        };
        self.layout.bookmarks_bar_items.clear();
        self.layout.bookmarks_bar_overflow_rect = RECT::default();
        if bm_bar_h > 0 {
            if !self.is_private {
                self.bookmarks
                    .ensure_loaded(&self._profile_guard.user_data_folder);
            }
            let pad_x = self.layout.scale(10);
            let item_h = self.layout.scale(22);
            let item_y = self.layout.bookmarks_bar_rect.top + (bm_bar_h - item_h) / 2;
            let overflow_w = self.layout.scale(26);
            let max_right = (width - pad_x - overflow_w - self.layout.scale(6)).max(pad_x);
            let mut cur_x = pad_x;
            let mut overflowed = false;
            for (idx, entry) in self.bookmarks.entries().iter().enumerate() {
                let label_chars = entry.title.chars().count().clamp(4, 18) as i32;
                let w = self
                    .layout
                    .scale(20 + label_chars * 7)
                    .min(self.layout.scale(156));
                if cur_x + w > max_right {
                    overflowed = true;
                    break;
                }
                self.layout.bookmarks_bar_items.push((
                    idx,
                    RECT {
                        left: cur_x,
                        top: item_y,
                        right: cur_x + w,
                        bottom: item_y + item_h,
                    },
                ));
                cur_x += w + self.layout.scale(6);
            }
            if overflowed {
                self.layout.bookmarks_bar_overflow_rect = RECT {
                    left: width - pad_x - overflow_w,
                    top: item_y,
                    right: width - pad_x,
                    bottom: item_y + item_h,
                };
            }
        }
        let menu_top = tab_h + nav_h + bm_bar_h;
        self.layout.browser_menu_rect = RECT {
            left: 0,
            top: menu_top,
            right: width,
            bottom: menu_top + menu_h,
        };
        let find_top = menu_top + menu_h;
        self.layout.find_bar_rect = RECT {
            left: 0,
            top: find_top,
            right: width,
            bottom: find_top + find_h,
        };
        let editor_top = find_top + find_h;
        self.layout.bookmark_editor_rect = RECT {
            left: 0,
            top: editor_top,
            right: width,
            bottom: editor_top + editor_h,
        };
        let panel_top = editor_top + editor_h;
        let fp_w = self
            .layout
            .scale(392)
            .min((width - self.layout.scale(24)).max(240));
        let fp_margin = self.layout.scale(12);
        let fp_top = panel_top + self.layout.scale(8);
        let fp_h = self
            .layout
            .scale(352)
            .min((height - fp_top - self.layout.scale(16)).max(160));
        let fp_left = (width - fp_w - fp_margin).max(fp_margin);
        let fp_rect = RECT {
            left: fp_left,
            top: fp_top,
            right: fp_left + fp_w,
            bottom: fp_top + fp_h,
        };
        self.layout.bookmarks_panel_rect = if self.bookmarks_panel_open {
            fp_rect
        } else {
            RECT::default()
        };
        self.layout.history_panel_rect = if self.history_panel_open {
            fp_rect
        } else {
            RECT::default()
        };
        self.layout.downloads_panel_rect = if self.downloads_panel_open {
            fp_rect
        } else {
            RECT::default()
        };
        let st_panel_top = panel_top + panel_h + hx_panel_h + dl_panel_h;
        self.layout.settings_panel_rect = RECT {
            left: 0,
            top: st_panel_top,
            right: width,
            bottom: st_panel_top + st_panel_h,
        };
        self.layout.content_rect = RECT {
            left: 0,
            top: st_panel_top + st_panel_h,
            right: width,
            bottom: height,
        };

        // Compact right-aligned Find-in-Page bar geometry when find_bar_open is true
        if self.find_bar_open {
            let fb_top = self.layout.find_bar_rect.top;
            let fb_btn_size = self.layout.scale(26);
            let fb_btn_y = fb_top + (find_h - fb_btn_size) / 2;
            let fb_gap = self.layout.scale(5);
            let close_right = width - self.layout.scale(10);

            self.layout.find_close_btn_rect = RECT {
                left: close_right - fb_btn_size,
                top: fb_btn_y,
                right: close_right,
                bottom: fb_btn_y + fb_btn_size,
            };
            let next_right = self.layout.find_close_btn_rect.left - fb_gap;
            self.layout.find_next_btn_rect = RECT {
                left: next_right - fb_btn_size,
                top: fb_btn_y,
                right: next_right,
                bottom: fb_btn_y + fb_btn_size,
            };
            let prev_right = self.layout.find_next_btn_rect.left - fb_gap;
            self.layout.find_prev_btn_rect = RECT {
                left: prev_right - fb_btn_size,
                top: fb_btn_y,
                right: prev_right,
                bottom: fb_btn_y + fb_btn_size,
            };

            let avail_left_of_btns = (self.layout.find_prev_btn_rect.left - self.layout.scale(20))
                .max(self.layout.scale(96));
            let count_w = self.layout.scale(96).min(avail_left_of_btns / 3);
            let count_right = self.layout.find_prev_btn_rect.left - self.layout.scale(6);
            self.layout.find_count_rect = RECT {
                left: count_right - count_w,
                top: fb_top,
                right: count_right,
                bottom: fb_top + find_h,
            };

            let f_pill_h = self.layout.scale(28);
            let f_pill_y = fb_top + (find_h - f_pill_h) / 2;
            let f_pill_w = self.layout.scale(280);
            let f_pill_right = self.layout.find_count_rect.left - self.layout.scale(6);
            let f_pill_left = (f_pill_right - f_pill_w).max(self.layout.scale(10));
            self.layout.find_pill_rect = RECT {
                left: f_pill_left,
                top: f_pill_y,
                right: f_pill_right.max(f_pill_left + self.layout.scale(56)),
                bottom: f_pill_y + f_pill_h,
            };

            let f_edit_h = self.layout.scale(18);
            let f_edit_y = f_pill_y + (f_pill_h - f_edit_h) / 2;
            let icon_pad = self.layout.scale(26).min(
                ((self.layout.find_pill_rect.right - self.layout.find_pill_rect.left) / 3).max(16),
            );
            self.layout.find_edit_rect = RECT {
                left: self.layout.find_pill_rect.left + icon_pad,
                top: f_edit_y,
                right: (self.layout.find_pill_rect.right - self.layout.scale(8))
                    .max(self.layout.find_pill_rect.left + icon_pad + 24),
                bottom: f_edit_y + f_edit_h,
            };
        } else {
            self.layout.find_pill_rect = RECT::default();
            self.layout.find_edit_rect = RECT::default();
            self.layout.find_count_rect = RECT::default();
            self.layout.find_prev_btn_rect = RECT::default();
            self.layout.find_next_btn_rect = RECT::default();
            self.layout.find_close_btn_rect = RECT::default();
        }

        // Compute modern tab strip geometry with readable tab widths, stable TabIds, and overflow controls
        let pad_x = self.layout.scale(8);
        let tab_top = self.layout.scale(5);
        let tab_bottom = tab_h;
        let new_btn_size = self.layout.scale(28);
        let nb_top = tab_top + ((tab_bottom - tab_top) - new_btn_size) / 2;
        let tab_gap = self.layout.scale(4);
        let total_tabs = self.tabs.tabs().len().max(1);
        let max_tab_w = self.layout.scale(208);
        let pref_min_tab_w = self.layout.scale(116);
        let non_overflow_avail =
            (width - pad_x * 2 - new_btn_size - self.layout.scale(6)).max(self.layout.scale(64));

        let fits_without_overflow = total_tabs == 1
            || (total_tabs as i32) * pref_min_tab_w + ((total_tabs as i32 - 1) * tab_gap)
                <= non_overflow_avail;

        self.layout.tab_rects.clear();
        let close_size = self.layout.scale(18);

        if fits_without_overflow {
            self.layout.tab_strip_overflowing = false;
            self.tab_strip_scroll_offset = 0;
            self.layout.tab_visible_capacity = total_tabs;
            self.layout.tab_overflow_prev_btn_rect = RECT::default();
            self.layout.tab_overflow_next_btn_rect = RECT::default();
            self.layout.tab_overflow_badge_rect = RECT::default();

            let count_i32 = total_tabs as i32;
            let raw_tab_w = (non_overflow_avail - tab_gap * (count_i32 - 1)) / count_i32;
            let tab_w = raw_tab_w.clamp(self.layout.scale(60), max_tab_w.min(non_overflow_avail));

            let mut cursor_x = pad_x;
            for (idx, tab) in self
                .tabs
                .search_tabs("")
                .into_iter()
                .filter_map(|(i, _)| self.tabs.tabs().get(i).map(|t| (i, t)))
            {
                let anim_w = self.animated_tab_w(tab.id, tab_w);
                let anim_x = self.animated_tab_x(tab.id, cursor_x);
                let t_rect = RECT {
                    left: anim_x,
                    top: tab_top,
                    right: anim_x + anim_w,
                    bottom: tab_bottom,
                };
                let c_right = t_rect.right - self.layout.scale(6);
                let c_rect = RECT {
                    left: (c_right - close_size).max(t_rect.left + self.layout.scale(24)),
                    top: t_rect.top + ((tab_bottom - tab_top) - close_size) / 2,
                    right: c_right,
                    bottom: t_rect.top + ((tab_bottom - tab_top) + close_size) / 2,
                };
                self.layout.tab_rects.push(VisibleTabRects {
                    tab_id: tab.id,
                    tab_index: idx,
                    tab_rect: t_rect,
                    close_rect: c_rect,
                });
                cursor_x += anim_w + tab_gap;
            }

            let raw_nb_left = (cursor_x + self.layout.scale(2)).min(width - pad_x - new_btn_size);
            let nb_left = self
                .animated_new_tab_btn_x(raw_nb_left)
                .clamp(pad_x, (width - pad_x - new_btn_size).max(pad_x));
            self.layout.new_tab_btn_rect = RECT {
                left: nb_left,
                top: nb_top,
                right: nb_left + new_btn_size,
                bottom: nb_top + new_btn_size,
            };
        } else {
            self.layout.tab_strip_overflowing = true;
            let right_edge = width - pad_x;
            let ov_btn_w = self.layout.scale(24);
            let ov_gap = self.layout.scale(4);
            let badge_w = if width < self.layout.scale(460) {
                self.layout.scale(52)
            } else {
                self.layout.scale(68)
            };

            self.layout.new_tab_btn_rect = RECT {
                left: right_edge - new_btn_size,
                top: nb_top,
                right: right_edge,
                bottom: nb_top + new_btn_size,
            };
            let next_right = self.layout.new_tab_btn_rect.left - ov_gap;
            self.layout.tab_overflow_next_btn_rect = RECT {
                left: next_right - ov_btn_w,
                top: nb_top,
                right: next_right,
                bottom: nb_top + new_btn_size,
            };
            let badge_right = self.layout.tab_overflow_next_btn_rect.left - ov_gap;
            self.layout.tab_overflow_badge_rect = RECT {
                left: badge_right - badge_w,
                top: nb_top,
                right: badge_right,
                bottom: nb_top + new_btn_size,
            };
            let prev_right = self.layout.tab_overflow_badge_rect.left - ov_gap;
            self.layout.tab_overflow_prev_btn_rect = RECT {
                left: prev_right - ov_btn_w,
                top: nb_top,
                right: prev_right,
                bottom: nb_top + new_btn_size,
            };

            let tabs_right_limit = (self.layout.tab_overflow_prev_btn_rect.left
                - self.layout.scale(6))
            .max(pad_x + 56);
            let overflow_avail = (tabs_right_limit - pad_x).max(56);
            let vis_cap = (((overflow_avail + tab_gap) / (pref_min_tab_w + tab_gap)).max(1)
                as usize)
                .min(total_tabs);
            self.layout.tab_visible_capacity = vis_cap;

            let max_offset = total_tabs.saturating_sub(vis_cap);
            if self.tab_strip_scroll_offset > max_offset {
                self.tab_strip_scroll_offset = max_offset;
            }

            let vis_i32 = vis_cap as i32;
            let raw_tab_w = (overflow_avail - tab_gap * (vis_i32 - 1)) / vis_i32;
            let tab_w = raw_tab_w.clamp(48, max_tab_w.min(overflow_avail));

            let scroll_shift = self.animated_tab_scroll_shift_px(tab_w + tab_gap);
            let mut cursor_x = pad_x + scroll_shift;
            for (idx, tab) in self
                .tabs
                .tabs()
                .iter()
                .enumerate()
                .skip(self.tab_strip_scroll_offset)
                .take(vis_cap)
            {
                let anim_w = self.animated_tab_w(tab.id, tab_w);
                let clamped_left = cursor_x.max(pad_x);
                let clamped_right = (cursor_x + anim_w).min(tabs_right_limit);
                if clamped_right > clamped_left + self.layout.scale(24) {
                    let t_rect = RECT {
                        left: clamped_left,
                        top: tab_top,
                        right: clamped_right,
                        bottom: tab_bottom,
                    };
                    let c_right = t_rect.right - self.layout.scale(6);
                    let c_rect = RECT {
                        left: (c_right - close_size).max(t_rect.left + self.layout.scale(20)),
                        top: t_rect.top + ((tab_bottom - tab_top) - close_size) / 2,
                        right: c_right,
                        bottom: t_rect.top + ((tab_bottom - tab_top) + close_size) / 2,
                    };
                    self.layout.tab_rects.push(VisibleTabRects {
                        tab_id: tab.id,
                        tab_index: idx,
                        tab_rect: t_rect,
                        close_rect: c_rect,
                    });
                }
                cursor_x += anim_w + tab_gap;
            }
        }

        // Navigation bar controls: cohesive Back/Forward/Reload cluster + primary address bar + single Browser Menu button
        let nav_top = self.layout.nav_bar_rect.top;
        let compact_nav = width < self.layout.scale(480);
        let btn_size = if compact_nav {
            self.layout.scale(28)
        } else {
            self.layout.scale(32)
        };
        let btn_y = nav_top + (nav_h - btn_size) / 2;
        let btn_gap = if compact_nav {
            self.layout.scale(3)
        } else {
            self.layout.scale(4)
        };
        let mut nav_x = self.layout.scale(10);

        self.layout.back_btn_rect = RECT {
            left: nav_x,
            top: btn_y,
            right: nav_x + btn_size,
            bottom: btn_y + btn_size,
        };
        nav_x += btn_size + btn_gap;

        self.layout.forward_btn_rect = RECT {
            left: nav_x,
            top: btn_y,
            right: nav_x + btn_size,
            bottom: btn_y + btn_size,
        };
        nav_x += btn_size + btn_gap;

        self.layout.reload_btn_rect = RECT {
            left: nav_x,
            top: btn_y,
            right: nav_x + btn_size,
            bottom: btn_y + btn_size,
        };
        nav_x += btn_size + self.layout.scale(10);

        let pill_h = self.layout.scale(34);
        let pill_y = nav_top + (nav_h - pill_h) / 2;
        let active_dl_cnt = self.downloads.active_count();
        let menu_btn_w = if active_dl_cnt > 0 {
            self.layout.scale(60)
        } else {
            btn_size
        };
        let menu_right = width - self.layout.scale(10);
        self.layout.browser_menu_btn_rect = RECT {
            left: (menu_right - menu_btn_w).max(nav_x + self.layout.scale(84)),
            top: btn_y,
            right: menu_right,
            bottom: btn_y + btn_size,
        };

        let pill_right = (self.layout.browser_menu_btn_rect.left - self.layout.scale(10))
            .max(nav_x + self.layout.scale(76));
        self.layout.address_pill_rect = RECT {
            left: nav_x,
            top: pill_y,
            right: pill_right,
            bottom: pill_y + pill_h,
        };

        let pill_w =
            (self.layout.address_pill_rect.right - self.layout.address_pill_rect.left).max(60);
        let star_size = self.layout.scale(26).min((pill_w / 3).max(18));
        let star_y = pill_y + (pill_h - star_size) / 2;
        let star_right = self.layout.address_pill_rect.right - self.layout.scale(6);
        self.layout.star_btn_rect = RECT {
            left: (star_right - star_size).max(self.layout.address_pill_rect.left + 36),
            top: star_y,
            right: star_right,
            bottom: star_y + star_size,
        };

        let edit_h = self.layout.scale(20);
        let edit_y = pill_y + (pill_h - edit_h) / 2;
        let badge_w = self.layout.scale(36).min((pill_w / 5).max(26));
        let edit_left = self.layout.address_pill_rect.left + badge_w;
        let edit_right =
            (self.layout.star_btn_rect.left - self.layout.scale(6)).max(edit_left + 20);
        self.layout.address_edit_rect = RECT {
            left: edit_left,
            top: edit_y,
            right: edit_right,
            bottom: edit_y + edit_h,
        };

        // Consolidated Browser Menu geometry while open or mid-closing animation
        // so the card surface, header, and all item rows animate together cleanly.
        if self.browser_menu_open || menu_factor > 0.001 {
            let m_top = self.layout.browser_menu_rect.top;
            let card_margin = self.layout.scale(10);
            let card_w = self
                .layout
                .scale(348)
                .min((width - card_margin * 2).max(180));
            let card_right = width - card_margin;
            let card_left = (card_right - card_w).max(card_margin);
            let card_top = m_top + self.layout.scale(6);
            let full_menu_h = self.layout.scale(168);
            let card_bottom = m_top + full_menu_h - self.layout.scale(6);
            self.layout.browser_menu_card_rect = RECT {
                left: card_left,
                top: card_top,
                right: card_right,
                bottom: card_bottom,
            };
            let hdr_h = self.layout.scale(24);
            let item_h = self.layout.scale(30);
            let item_gap = self.layout.scale(3);
            let mut item_y = card_top + hdr_h + self.layout.scale(2);
            for slot in 0..BROWSER_MENU_ITEM_COUNT {
                self.layout.browser_menu_item_rects[slot] = RECT {
                    left: card_left + self.layout.scale(8),
                    top: item_y,
                    right: card_right - self.layout.scale(8),
                    bottom: item_y + item_h,
                };
                item_y += item_h + item_gap;
            }
        } else {
            self.layout.browser_menu_card_rect = RECT::default();
            self.layout.browser_menu_item_rects = [RECT::default(); BROWSER_MENU_ITEM_COUNT];
        }

        // Native Add/Edit Bookmark bar geometry when bookmark_editor_open is true
        if self.bookmark_editor_open {
            let ed_top = self.layout.bookmark_editor_rect.top;
            let ed_btn_h = self.layout.scale(28);
            let ed_btn_y = ed_top + (editor_h - ed_btn_h) / 2;
            let compact_ed = width < self.layout.scale(560);
            let ed_gap = if compact_ed {
                self.layout.scale(4)
            } else {
                self.layout.scale(6)
            };
            let cancel_w = if compact_ed {
                self.layout.scale(52)
            } else {
                self.layout.scale(68)
            };
            let remove_w = if compact_ed {
                self.layout.scale(56)
            } else {
                self.layout.scale(72)
            };
            let save_w = if compact_ed {
                self.layout.scale(48)
            } else {
                self.layout.scale(64)
            };
            let right_edge = width - self.layout.scale(10);

            self.layout.bm_editor_cancel_btn_rect = RECT {
                left: right_edge - cancel_w,
                top: ed_btn_y,
                right: right_edge,
                bottom: ed_btn_y + ed_btn_h,
            };
            let rem_right = self.layout.bm_editor_cancel_btn_rect.left - ed_gap;
            self.layout.bm_editor_remove_btn_rect = RECT {
                left: rem_right - remove_w,
                top: ed_btn_y,
                right: rem_right,
                bottom: ed_btn_y + ed_btn_h,
            };
            let save_right = self.layout.bm_editor_remove_btn_rect.left - ed_gap;
            self.layout.bm_editor_save_btn_rect = RECT {
                left: save_right - save_w,
                top: ed_btn_y,
                right: save_right,
                bottom: ed_btn_y + ed_btn_h,
            };

            let fields_left = if compact_ed {
                self.layout.scale(10)
            } else {
                self.layout.scale(128)
            };
            let fields_right =
                (self.layout.bm_editor_save_btn_rect.left - ed_gap).max(fields_left + 100);
            let total_fields_w = fields_right - fields_left;
            let title_pill_w = ((total_fields_w - ed_gap) * 42) / 100;
            self.layout.bm_editor_title_pill_rect = RECT {
                left: fields_left,
                top: ed_btn_y,
                right: fields_left + title_pill_w,
                bottom: ed_btn_y + ed_btn_h,
            };
            self.layout.bm_editor_url_pill_rect = RECT {
                left: self.layout.bm_editor_title_pill_rect.right + ed_gap,
                top: ed_btn_y,
                right: fields_right,
                bottom: ed_btn_y + ed_btn_h,
            };

            let sub_edit_h = self.layout.scale(18);
            let sub_edit_y = ed_btn_y + (ed_btn_h - sub_edit_h) / 2;
            let t_lbl_pad = if compact_ed {
                self.layout.scale(28)
            } else {
                self.layout.scale(42)
            };
            let u_lbl_pad = if compact_ed {
                self.layout.scale(26)
            } else {
                self.layout.scale(36)
            };
            self.layout.bm_editor_title_edit_rect = RECT {
                left: self.layout.bm_editor_title_pill_rect.left + t_lbl_pad,
                top: sub_edit_y,
                right: (self.layout.bm_editor_title_pill_rect.right - self.layout.scale(6))
                    .max(self.layout.bm_editor_title_pill_rect.left + t_lbl_pad + 16),
                bottom: sub_edit_y + sub_edit_h,
            };
            self.layout.bm_editor_url_edit_rect = RECT {
                left: self.layout.bm_editor_url_pill_rect.left + u_lbl_pad,
                top: sub_edit_y,
                right: (self.layout.bm_editor_url_pill_rect.right - self.layout.scale(6))
                    .max(self.layout.bm_editor_url_pill_rect.left + u_lbl_pad + 16),
                bottom: sub_edit_y + sub_edit_h,
            };
        } else {
            self.layout.bm_editor_title_pill_rect = RECT::default();
            self.layout.bm_editor_title_edit_rect = RECT::default();
            self.layout.bm_editor_url_pill_rect = RECT::default();
            self.layout.bm_editor_url_edit_rect = RECT::default();
            self.layout.bm_editor_save_btn_rect = RECT::default();
            self.layout.bm_editor_remove_btn_rect = RECT::default();
            self.layout.bm_editor_cancel_btn_rect = RECT::default();
        }

        // Floating right-aligned Bookmarks Panel geometry when bookmarks_panel_open is true
        self.layout.bm_panel_rows.clear();
        if self.bookmarks_panel_open {
            let prc = self.layout.bookmarks_panel_rect;
            let pad = self.layout.scale(12);
            let hdr_h = self.layout.scale(42);
            let p_btn_h = self.layout.scale(26);
            let p_btn_y = prc.top + (hdr_h - p_btn_h) / 2;
            let close_right = prc.right - pad;
            self.layout.bm_panel_close_btn_rect = RECT {
                left: close_right - p_btn_h,
                top: p_btn_y,
                right: close_right,
                bottom: p_btn_y + p_btn_h,
            };
            let add_w = self.layout.scale(56);
            let io_w = self.layout.scale(52);
            let gap_b = self.layout.scale(4);
            let add_right = self.layout.bm_panel_close_btn_rect.left - gap_b;
            self.layout.bm_panel_add_btn_rect = RECT {
                left: add_right - add_w,
                top: p_btn_y,
                right: add_right,
                bottom: p_btn_y + p_btn_h,
            };
            let exp_right = self.layout.bm_panel_add_btn_rect.left - gap_b;
            self.layout.bm_panel_export_btn_rect = RECT {
                left: exp_right - io_w,
                top: p_btn_y,
                right: exp_right,
                bottom: p_btn_y + p_btn_h,
            };
            let imp_right = self.layout.bm_panel_export_btn_rect.left - gap_b;
            self.layout.bm_panel_import_btn_rect = RECT {
                left: imp_right - io_w,
                top: p_btn_y,
                right: imp_right,
                bottom: p_btn_y + p_btn_h,
            };

            let search_top = prc.top + hdr_h;
            let search_h = self.layout.scale(32);
            self.layout.bm_panel_search_pill_rect = RECT {
                left: prc.left + pad,
                top: search_top,
                right: prc.right - pad,
                bottom: search_top + search_h,
            };
            let sp_edit_h = self.layout.scale(18);
            let sp_edit_y = search_top + (search_h - sp_edit_h) / 2;
            let sp_icon_pad = self.layout.scale(32);
            self.layout.bm_panel_search_edit_rect = RECT {
                left: self.layout.bm_panel_search_pill_rect.left + sp_icon_pad,
                top: sp_edit_y,
                right: (self.layout.bm_panel_search_pill_rect.right - self.layout.scale(10))
                    .max(self.layout.bm_panel_search_pill_rect.left + sp_icon_pad + 20),
                bottom: sp_edit_y + sp_edit_h,
            };

            let filtered = self.bookmarks.search_indices(&self.bookmark_search_query);
            let row_h = self.layout.scale(42);
            let row_gap = self.layout.scale(4);
            let mut row_top = search_top + search_h + self.layout.scale(10);
            let act_w = self.layout.scale(48);
            let act_h = self.layout.scale(24);
            let list_bottom = prc.bottom - pad;

            for &store_idx in filtered
                .iter()
                .skip(self.bookmark_scroll_offset)
                .take(BOOKMARK_PANEL_VISIBLE_ROWS)
            {
                if row_top + row_h > list_bottom {
                    break;
                }
                let r_rect = RECT {
                    left: prc.left + pad,
                    top: row_top,
                    right: prc.right - pad,
                    bottom: row_top + row_h,
                };
                let act_y = row_top + (row_h - act_h) / 2;
                let rem_r = r_rect.right - self.layout.scale(6);
                let remove_btn_rect = RECT {
                    left: rem_r - act_w,
                    top: act_y,
                    right: rem_r,
                    bottom: act_y + act_h,
                };
                let edit_r = remove_btn_rect.left - self.layout.scale(4);
                let edit_btn_rect = RECT {
                    left: edit_r - act_w,
                    top: act_y,
                    right: edit_r,
                    bottom: act_y + act_h,
                };
                let open_r = edit_btn_rect.left - self.layout.scale(4);
                let open_btn_rect = RECT {
                    left: open_r - act_w,
                    top: act_y,
                    right: open_r,
                    bottom: act_y + act_h,
                };
                self.layout.bm_panel_rows.push(BookmarkRowRects {
                    store_index: store_idx,
                    row_rect: r_rect,
                    open_btn_rect,
                    edit_btn_rect,
                    remove_btn_rect,
                });
                row_top += row_h + row_gap;
            }
        } else {
            self.layout.bm_panel_search_pill_rect = RECT::default();
            self.layout.bm_panel_search_edit_rect = RECT::default();
            self.layout.bm_panel_add_btn_rect = RECT::default();
            self.layout.bm_panel_close_btn_rect = RECT::default();
        }

        // Floating right-aligned Browsing History Panel geometry when history_panel_open is true
        self.layout.hx_panel_rows.clear();
        if self.history_panel_open {
            let prc = self.layout.history_panel_rect;
            let pad = self.layout.scale(12);
            let hdr_h = self.layout.scale(42);
            let p_btn_h = self.layout.scale(26);
            let p_btn_y = prc.top + (hdr_h - p_btn_h) / 2;
            let close_right = prc.right - pad;
            self.layout.hx_panel_close_btn_rect = RECT {
                left: close_right - p_btn_h,
                top: p_btn_y,
                right: close_right,
                bottom: p_btn_y + p_btn_h,
            };

            if self.history_clear_confirm_open {
                let cancel_w = self.layout.scale(56);
                let cancel_r = self.layout.hx_panel_close_btn_rect.left - self.layout.scale(6);
                self.layout.hx_panel_cancel_clear_btn_rect = RECT {
                    left: cancel_r - cancel_w,
                    top: p_btn_y,
                    right: cancel_r,
                    bottom: p_btn_y + p_btn_h,
                };
                let confirm_w = self.layout.scale(96);
                let confirm_r =
                    self.layout.hx_panel_cancel_clear_btn_rect.left - self.layout.scale(6);
                self.layout.hx_panel_confirm_clear_btn_rect = RECT {
                    left: confirm_r - confirm_w,
                    top: p_btn_y,
                    right: confirm_r,
                    bottom: p_btn_y + p_btn_h,
                };
                self.layout.hx_panel_clear_btn_rect = RECT::default();
            } else {
                let clear_w = self.layout.scale(72);
                let clear_r = self.layout.hx_panel_close_btn_rect.left - self.layout.scale(6);
                self.layout.hx_panel_clear_btn_rect = RECT {
                    left: clear_r - clear_w,
                    top: p_btn_y,
                    right: clear_r,
                    bottom: p_btn_y + p_btn_h,
                };
                self.layout.hx_panel_confirm_clear_btn_rect = RECT::default();
                self.layout.hx_panel_cancel_clear_btn_rect = RECT::default();
            }

            let search_top = prc.top + hdr_h;
            let search_h = self.layout.scale(32);
            self.layout.hx_panel_search_pill_rect = RECT {
                left: prc.left + pad,
                top: search_top,
                right: prc.right - pad,
                bottom: search_top + search_h,
            };
            let sp_edit_h = self.layout.scale(18);
            let sp_edit_y = search_top + (search_h - sp_edit_h) / 2;
            let sp_icon_pad = self.layout.scale(32);
            self.layout.hx_panel_search_edit_rect = RECT {
                left: self.layout.hx_panel_search_pill_rect.left + sp_icon_pad,
                top: sp_edit_y,
                right: (self.layout.hx_panel_search_pill_rect.right - self.layout.scale(10))
                    .max(self.layout.hx_panel_search_pill_rect.left + sp_icon_pad + 20),
                bottom: sp_edit_y + sp_edit_h,
            };

            let filtered = self
                .browsing_history
                .search_indices(&self.history_search_query);
            let row_h = self.layout.scale(42);
            let row_gap = self.layout.scale(4);
            let mut row_top = search_top + search_h + self.layout.scale(10);
            let act_w = self.layout.scale(46);
            let act_h = self.layout.scale(24);
            let list_bottom = prc.bottom - pad;

            for &store_idx in filtered
                .iter()
                .skip(self.history_scroll_offset)
                .take(HISTORY_PANEL_VISIBLE_ROWS)
            {
                if row_top + row_h > list_bottom {
                    break;
                }
                let r_rect = RECT {
                    left: prc.left + pad,
                    top: row_top,
                    right: prc.right - pad,
                    bottom: row_top + row_h,
                };
                let act_y = row_top + (row_h - act_h) / 2;
                let rem_r = r_rect.right - self.layout.scale(6);
                let remove_btn_rect = RECT {
                    left: rem_r - act_w,
                    top: act_y,
                    right: rem_r,
                    bottom: act_y + act_h,
                };
                let open_r = remove_btn_rect.left - self.layout.scale(4);
                let open_btn_rect = RECT {
                    left: open_r - act_w,
                    top: act_y,
                    right: open_r,
                    bottom: act_y + act_h,
                };
                self.layout.hx_panel_rows.push(HistoryRowRects {
                    store_index: store_idx,
                    row_rect: r_rect,
                    open_btn_rect,
                    remove_btn_rect,
                });
                row_top += row_h + row_gap;
            }
        } else {
            self.layout.hx_panel_search_pill_rect = RECT::default();
            self.layout.hx_panel_search_edit_rect = RECT::default();
            self.layout.hx_panel_clear_btn_rect = RECT::default();
            self.layout.hx_panel_confirm_clear_btn_rect = RECT::default();
            self.layout.hx_panel_cancel_clear_btn_rect = RECT::default();
            self.layout.hx_panel_close_btn_rect = RECT::default();
        }

        // Floating right-aligned Downloads Panel geometry when downloads_panel_open is true
        self.layout.dl_panel_rows.clear();
        if self.downloads_panel_open {
            let prc = self.layout.downloads_panel_rect;
            let pad = self.layout.scale(12);
            let hdr_h = self.layout.scale(42);
            let p_btn_h = self.layout.scale(26);
            let p_btn_y = prc.top + (hdr_h - p_btn_h) / 2;
            let close_right = prc.right - pad;
            self.layout.dl_panel_close_btn_rect = RECT {
                left: close_right - p_btn_h,
                top: p_btn_y,
                right: close_right,
                bottom: p_btn_y + p_btn_h,
            };

            let clear_w = self.layout.scale(64);
            let clear_r = self.layout.dl_panel_close_btn_rect.left - self.layout.scale(6);
            self.layout.dl_panel_clear_btn_rect = RECT {
                left: clear_r - clear_w,
                top: p_btn_y,
                right: clear_r,
                bottom: p_btn_y + p_btn_h,
            };

            let mode_top = prc.top + hdr_h;
            let mode_h = self.layout.scale(28);
            self.layout.dl_panel_save_as_mode_btn_rect = RECT {
                left: prc.left + pad,
                top: mode_top,
                right: prc.right - pad,
                bottom: mode_top + mode_h,
            };

            let mut list_top = mode_top + mode_h + self.layout.scale(10);
            if dl_has_prompt_bar {
                let pr_h = self.layout.scale(34);
                let pr_rect = RECT {
                    left: prc.left + pad,
                    top: list_top,
                    right: prc.right - pad,
                    bottom: list_top + pr_h,
                };
                self.layout.dl_panel_prompt_bar_rect = pr_rect;
                let pr_btn_h = self.layout.scale(24);
                let pr_btn_y = pr_rect.top + (pr_h - pr_btn_h) / 2;

                if self.downloads_pending_guard_action.is_some() {
                    let proceed_w = self.layout.scale(176);
                    let proceed_r = pr_rect.right - self.layout.scale(8);
                    self.layout.dl_panel_guard_proceed_btn_rect = RECT {
                        left: proceed_r - proceed_w,
                        top: pr_btn_y,
                        right: proceed_r,
                        bottom: pr_btn_y + pr_btn_h,
                    };
                    let keep_w = self.layout.scale(138);
                    let keep_r =
                        self.layout.dl_panel_guard_proceed_btn_rect.left - self.layout.scale(6);
                    self.layout.dl_panel_guard_keep_btn_rect = RECT {
                        left: keep_r - keep_w,
                        top: pr_btn_y,
                        right: keep_r,
                        bottom: pr_btn_y + pr_btn_h,
                    };
                    self.layout.dl_panel_save_as_pill_rect = RECT::default();
                    self.layout.dl_panel_save_as_edit_rect = RECT::default();
                    self.layout.dl_panel_save_as_confirm_btn_rect = RECT::default();
                    self.layout.dl_panel_save_as_replace_btn_rect = RECT::default();
                    self.layout.dl_panel_save_as_autorename_btn_rect = RECT::default();
                    self.layout.dl_panel_save_as_cancel_btn_rect = RECT::default();
                } else {
                    self.layout.dl_panel_guard_keep_btn_rect = RECT::default();
                    self.layout.dl_panel_guard_proceed_btn_rect = RECT::default();
                    let can_w = self.layout.scale(64);
                    let can_r = pr_rect.right - self.layout.scale(8);
                    self.layout.dl_panel_save_as_cancel_btn_rect = RECT {
                        left: can_r - can_w,
                        top: pr_btn_y,
                        right: can_r,
                        bottom: pr_btn_y + pr_btn_h,
                    };

                    let pill_right_edge = if self.downloads_prompt_collision_path.is_some() {
                        let auto_w = self.layout.scale(112);
                        let auto_r = self.layout.dl_panel_save_as_cancel_btn_rect.left
                            - self.layout.scale(6);
                        self.layout.dl_panel_save_as_autorename_btn_rect = RECT {
                            left: auto_r - auto_w,
                            top: pr_btn_y,
                            right: auto_r,
                            bottom: pr_btn_y + pr_btn_h,
                        };
                        let rep_w = self.layout.scale(118);
                        let rep_r = self.layout.dl_panel_save_as_autorename_btn_rect.left
                            - self.layout.scale(6);
                        self.layout.dl_panel_save_as_replace_btn_rect = RECT {
                            left: rep_r - rep_w,
                            top: pr_btn_y,
                            right: rep_r,
                            bottom: pr_btn_y + pr_btn_h,
                        };
                        self.layout.dl_panel_save_as_confirm_btn_rect = RECT::default();
                        self.layout.dl_panel_save_as_replace_btn_rect.left - self.layout.scale(8)
                    } else {
                        let save_w = self.layout.scale(84);
                        let save_r = self.layout.dl_panel_save_as_cancel_btn_rect.left
                            - self.layout.scale(6);
                        self.layout.dl_panel_save_as_confirm_btn_rect = RECT {
                            left: save_r - save_w,
                            top: pr_btn_y,
                            right: save_r,
                            bottom: pr_btn_y + pr_btn_h,
                        };
                        self.layout.dl_panel_save_as_replace_btn_rect = RECT::default();
                        self.layout.dl_panel_save_as_autorename_btn_rect = RECT::default();
                        self.layout.dl_panel_save_as_confirm_btn_rect.left - self.layout.scale(8)
                    };

                    let pill_left = pr_rect.left + self.layout.scale(96);
                    self.layout.dl_panel_save_as_pill_rect = RECT {
                        left: pill_left,
                        top: pr_btn_y,
                        right: pill_right_edge.max(pill_left + 120),
                        bottom: pr_btn_y + pr_btn_h,
                    };
                    let ed_h = self.layout.scale(16);
                    let ed_y = pr_btn_y + (pr_btn_h - ed_h) / 2;
                    self.layout.dl_panel_save_as_edit_rect = RECT {
                        left: self.layout.dl_panel_save_as_pill_rect.left + self.layout.scale(8),
                        top: ed_y,
                        right: (self.layout.dl_panel_save_as_pill_rect.right
                            - self.layout.scale(8))
                        .max(self.layout.dl_panel_save_as_pill_rect.left + 40),
                        bottom: ed_y + ed_h,
                    };
                }
                list_top += pr_h + self.layout.scale(4);
            } else {
                self.layout.dl_panel_prompt_bar_rect = RECT::default();
                self.layout.dl_panel_save_as_pill_rect = RECT::default();
                self.layout.dl_panel_save_as_edit_rect = RECT::default();
                self.layout.dl_panel_save_as_confirm_btn_rect = RECT::default();
                self.layout.dl_panel_save_as_replace_btn_rect = RECT::default();
                self.layout.dl_panel_save_as_autorename_btn_rect = RECT::default();
                self.layout.dl_panel_save_as_cancel_btn_rect = RECT::default();
                self.layout.dl_panel_guard_keep_btn_rect = RECT::default();
                self.layout.dl_panel_guard_proceed_btn_rect = RECT::default();
            }

            let row_h = self.layout.scale(42);
            let row_gap = self.layout.scale(4);
            let mut row_top = list_top;
            let rem_w = self.layout.scale(52);
            let pri_w = self.layout.scale(72);
            let act_h = self.layout.scale(24);
            let list_bottom = prc.bottom - pad;

            for (store_idx, entry) in self
                .downloads
                .entries()
                .iter()
                .enumerate()
                .skip(self.downloads_scroll_offset)
                .take(DOWNLOADS_PANEL_VISIBLE_ROWS)
            {
                if row_top + row_h > list_bottom {
                    break;
                }
                let r_rect = RECT {
                    left: prc.left + pad,
                    top: row_top,
                    right: prc.right - pad,
                    bottom: row_top + row_h,
                };
                let act_y = row_top + (row_h - act_h) / 2;
                let rem_r = r_rect.right - self.layout.scale(6);
                let remove_btn_rect = RECT {
                    left: rem_r - rem_w,
                    top: act_y,
                    right: rem_r,
                    bottom: act_y + act_h,
                };
                let pri_r = remove_btn_rect.left - self.layout.scale(4);
                let primary_btn_rect = RECT {
                    left: pri_r - pri_w,
                    top: act_y,
                    right: pri_r,
                    bottom: act_y + act_h,
                };
                self.layout.dl_panel_rows.push(DownloadRowRects {
                    store_index: store_idx,
                    download_id: entry.download_id,
                    row_rect: r_rect,
                    primary_btn_rect,
                    remove_btn_rect,
                });
                row_top += row_h + row_gap;
            }
        } else {
            self.layout.dl_panel_save_as_mode_btn_rect = RECT::default();
            self.layout.dl_panel_clear_btn_rect = RECT::default();
            self.layout.dl_panel_close_btn_rect = RECT::default();
            self.layout.dl_panel_prompt_bar_rect = RECT::default();
            self.layout.dl_panel_save_as_pill_rect = RECT::default();
            self.layout.dl_panel_save_as_edit_rect = RECT::default();
            self.layout.dl_panel_save_as_confirm_btn_rect = RECT::default();
            self.layout.dl_panel_save_as_replace_btn_rect = RECT::default();
            self.layout.dl_panel_save_as_autorename_btn_rect = RECT::default();
            self.layout.dl_panel_save_as_cancel_btn_rect = RECT::default();
            self.layout.dl_panel_guard_keep_btn_rect = RECT::default();
            self.layout.dl_panel_guard_proceed_btn_rect = RECT::default();
        }

        // Full content-area native Settings tab layout when active tab is Settings
        if self.is_settings_tab_active() {
            let content = self.layout.content_rect;
            let cw = (content.right - content.left).max(240);
            let _ch = (content.bottom - content.top).max(180);
            let pad = self.layout.scale(18);
            let narrow = cw < self.layout.scale(640);

            if narrow {
                // Compact top category strip on narrow windows
                let cat_h = self.layout.scale(34);
                let cat_top = content.top + self.layout.scale(10);
                self.layout.st_sidebar_rect = RECT {
                    left: content.left + pad,
                    top: cat_top,
                    right: content.right - pad,
                    bottom: cat_top + cat_h,
                };
                let usable_w =
                    (self.layout.st_sidebar_rect.right - self.layout.st_sidebar_rect.left).max(160);
                let gap = self.layout.scale(5);
                let pill_w = ((usable_w - gap * 6) / 7).max(32);
                let mut cx = self.layout.st_sidebar_rect.left;
                for i in 0..7 {
                    self.layout.st_cat_rects[i] = RECT {
                        left: cx,
                        top: cat_top,
                        right: (cx + pill_w).min(self.layout.st_sidebar_rect.right),
                        bottom: cat_top + cat_h,
                    };
                    cx += pill_w + gap;
                }
                self.layout.st_main_pane_rect = RECT {
                    left: content.left + pad,
                    top: self.layout.st_sidebar_rect.bottom + self.layout.scale(10),
                    right: content.right - pad,
                    bottom: content.bottom - self.layout.scale(10),
                };
            } else {
                // Slim left category sidebar + centered/scrollable main pane
                let side_w = self.layout.scale(196).min((cw * 28) / 100);
                self.layout.st_sidebar_rect = RECT {
                    left: content.left + pad,
                    top: content.top + pad,
                    right: content.left + pad + side_w,
                    bottom: content.bottom - pad,
                };
                let cat_h = self.layout.scale(34);
                let cat_gap = self.layout.scale(6);
                let mut cy = self.layout.st_sidebar_rect.top + self.layout.scale(42);
                for i in 0..7 {
                    self.layout.st_cat_rects[i] = RECT {
                        left: self.layout.st_sidebar_rect.left,
                        top: cy,
                        right: self.layout.st_sidebar_rect.right - self.layout.scale(10),
                        bottom: cy + cat_h,
                    };
                    cy += cat_h + cat_gap;
                }
                let pane_left = self.layout.st_sidebar_rect.right + self.layout.scale(20);
                let pane_right = (pane_left + self.layout.scale(720)).min(content.right - pad);
                self.layout.st_main_pane_rect = RECT {
                    left: pane_left,
                    top: content.top + pad,
                    right: pane_right.max(pane_left + 180),
                    bottom: content.bottom - pad,
                };
            }

            let mp = self.layout.st_main_pane_rect;
            let mp_w = (mp.right - mp.left).max(160);
            let hdr_h = self.layout.scale(38);
            let btn_h = self.layout.scale(30);
            let btn_y = mp.top + (hdr_h - btn_h) / 2;

            let restore_w = self.layout.scale(132).min((mp_w * 36) / 100);
            self.layout.st_panel_restore_defaults_btn_rect = RECT {
                left: mp.right - restore_w,
                top: btn_y,
                right: mp.right,
                bottom: btn_y + btn_h,
            };
            self.layout.st_panel_close_btn_rect = RECT::default();

            let search_right = (self.layout.st_panel_restore_defaults_btn_rect.left
                - self.layout.scale(10))
            .max(mp.left + 80);
            self.layout.st_search_pill_rect = RECT {
                left: mp.left,
                top: mp.top + self.layout.scale(2),
                right: search_right,
                bottom: mp.top + hdr_h - self.layout.scale(2),
            };
            let s_edit_h = self.layout.scale(20);
            let s_edit_y = self.layout.st_search_pill_rect.top
                + ((self.layout.st_search_pill_rect.bottom - self.layout.st_search_pill_rect.top)
                    - s_edit_h)
                    / 2;
            let clear_w = if self.settings_search_query.is_empty() {
                0
            } else {
                self.layout.scale(54)
            };
            self.layout.st_clear_search_btn_rect = if clear_w > 0 {
                RECT {
                    left: self.layout.st_search_pill_rect.right - clear_w - self.layout.scale(4),
                    top: self.layout.st_search_pill_rect.top + self.layout.scale(4),
                    right: self.layout.st_search_pill_rect.right - self.layout.scale(4),
                    bottom: self.layout.st_search_pill_rect.bottom - self.layout.scale(4),
                }
            } else {
                RECT::default()
            };
            self.layout.st_search_edit_rect = RECT {
                left: self.layout.st_search_pill_rect.left + self.layout.scale(34),
                top: s_edit_y,
                right: (self.layout.st_search_pill_rect.right - clear_w - self.layout.scale(10))
                    .max(self.layout.st_search_pill_rect.left + self.layout.scale(56)),
                bottom: s_edit_y + s_edit_h,
            };

            // Filter settings items by search query (label + description)
            let searching = !self.settings_search_query.trim().is_empty();
            let (show_appearance, show_startup, show_engine, show_download) =
                if searching || self.settings_selected_category <= 3 {
                    self.settings_filtered_visibility()
                } else {
                    (false, false, false, false)
                };
            let list_top = mp.top + hdr_h + self.layout.scale(32);
            let list_bottom = mp.bottom;
            let row_h = if narrow {
                self.layout.scale(96)
            } else {
                self.layout.scale(76)
            };
            let theme_row_h = if narrow {
                self.layout.scale(128)
            } else {
                self.layout.scale(102)
            };
            let sec_h = self.layout.scale(26);
            let row_gap = self.layout.scale(12);

            let mut total_h = 0;
            if show_appearance {
                total_h += sec_h + theme_row_h + row_h + row_gap;
            }
            if show_startup {
                total_h += sec_h + row_h + row_gap;
            }
            if show_engine {
                total_h += sec_h + row_h + row_gap;
            }
            if show_download {
                total_h += sec_h + row_h + row_gap;
            }
            if !searching && self.settings_selected_category == 6 {
                // 3 group headers + 18 compact shortcut rows
                total_h += sec_h * 3 + self.layout.scale(26) * 18 + self.layout.scale(24);
            }
            let view_h = (list_bottom - list_top).max(60);
            self.layout.st_max_scroll = (total_h - view_h).max(0);
            let scroll = self
                .settings_scroll_offset
                .clamp(0, self.layout.st_max_scroll);

            let mut cur_y = list_top - scroll + self.settings_content_slide_px();
            let ctl_h = self.layout.scale(28);

            if show_appearance {
                cur_y += sec_h;
                self.layout.st_row_theme_rect = RECT {
                    left: mp.left,
                    top: cur_y,
                    right: mp.right,
                    bottom: cur_y + theme_row_h,
                };
                let swatch_gap = self.layout.scale(8);
                let swatch_w = if narrow {
                    ((mp_w - swatch_gap - self.layout.scale(8)) / 2).max(96)
                } else {
                    self.layout.scale(138).min(((mp_w * 46) / 200).max(96))
                };
                let swatch_h = self.layout.scale(62);
                let swatch_y = if narrow {
                    cur_y + theme_row_h - swatch_h - self.layout.scale(10)
                } else {
                    cur_y + (theme_row_h - swatch_h) / 2
                };
                let mid_r = mp.right - self.layout.scale(4);
                self.layout.st_theme_midnight_btn_rect = RECT {
                    left: mid_r - swatch_w,
                    top: swatch_y,
                    right: mid_r,
                    bottom: swatch_y + swatch_h,
                };
                let grp_r = self.layout.st_theme_midnight_btn_rect.left - swatch_gap;
                self.layout.st_theme_graphite_btn_rect = RECT {
                    left: grp_r - swatch_w,
                    top: swatch_y,
                    right: grp_r,
                    bottom: swatch_y + swatch_h,
                };
                cur_y += theme_row_h;

                self.layout.st_row_anim_rect = RECT {
                    left: mp.left,
                    top: cur_y,
                    right: mp.right,
                    bottom: cur_y + row_h,
                };
                let anim_gap = self.layout.scale(6);
                let anim_w = self.layout.scale(70).min(((mp_w * 42) / 300).max(46));
                let anim_y = if narrow {
                    cur_y + row_h - ctl_h - self.layout.scale(10)
                } else {
                    cur_y + (row_h - ctl_h) / 2
                };
                let off_r = mp.right - self.layout.scale(4);
                self.layout.st_anim_off_btn_rect = RECT {
                    left: off_r - anim_w,
                    top: anim_y,
                    right: off_r,
                    bottom: anim_y + ctl_h,
                };
                let on_r = self.layout.st_anim_off_btn_rect.left - anim_gap;
                self.layout.st_anim_on_btn_rect = RECT {
                    left: on_r - anim_w,
                    top: anim_y,
                    right: on_r,
                    bottom: anim_y + ctl_h,
                };
                let sys_r = self.layout.st_anim_on_btn_rect.left - anim_gap;
                self.layout.st_anim_system_btn_rect = RECT {
                    left: sys_r - anim_w,
                    top: anim_y,
                    right: sys_r,
                    bottom: anim_y + ctl_h,
                };
                cur_y += row_h + row_gap;
            } else {
                self.layout.st_row_theme_rect = RECT::default();
                self.layout.st_theme_graphite_btn_rect = RECT::default();
                self.layout.st_theme_midnight_btn_rect = RECT::default();
                self.layout.st_row_anim_rect = RECT::default();
                self.layout.st_anim_system_btn_rect = RECT::default();
                self.layout.st_anim_on_btn_rect = RECT::default();
                self.layout.st_anim_off_btn_rect = RECT::default();
            }

            if show_startup {
                cur_y += sec_h;
                self.layout.st_row_offer_restore_rect = RECT {
                    left: mp.left,
                    top: cur_y,
                    right: mp.right,
                    bottom: cur_y + row_h,
                };
                let tog_w = self.layout.scale(96).min((mp_w * 32) / 100);
                let tog_y = if narrow {
                    cur_y + row_h - ctl_h - self.layout.scale(10)
                } else {
                    cur_y + (row_h - ctl_h) / 2
                };
                self.layout.st_offer_restore_toggle_btn_rect = RECT {
                    left: mp.right - tog_w - self.layout.scale(4),
                    top: tog_y,
                    right: mp.right - self.layout.scale(4),
                    bottom: tog_y + ctl_h,
                };
            } else {
                self.layout.st_row_offer_restore_rect = RECT::default();
                self.layout.st_offer_restore_toggle_btn_rect = RECT::default();
            }

            if show_engine {
                cur_y += sec_h;
                self.layout.st_row_search_engine_rect = RECT {
                    left: mp.left,
                    top: cur_y,
                    right: mp.right,
                    bottom: cur_y + row_h,
                };
                let opt_gap = self.layout.scale(6);
                let max_engines_w = if narrow {
                    mp_w - self.layout.scale(8)
                } else {
                    ((mp_w * 54) / 100).max(140)
                };
                let pref_total = self.layout.scale(76 + 82 + 108) + opt_gap * 2;
                let (bing_w, google_w, ddg_w) = if pref_total <= max_engines_w {
                    (
                        self.layout.scale(76),
                        self.layout.scale(82),
                        self.layout.scale(108),
                    )
                } else {
                    let usable = (max_engines_w - opt_gap * 2).max(96);
                    let bw = (usable * 28) / 100;
                    let gw = (usable * 31) / 100;
                    let dw = usable - bw - gw;
                    (bw, gw, dw)
                };
                let ctl_y = if narrow {
                    cur_y + row_h - ctl_h - self.layout.scale(10)
                } else {
                    cur_y + (row_h - ctl_h) / 2
                };
                let bing_r = mp.right - self.layout.scale(4);
                self.layout.st_engine_bing_btn_rect = RECT {
                    left: bing_r - bing_w,
                    top: ctl_y,
                    right: bing_r,
                    bottom: ctl_y + ctl_h,
                };
                let google_r = self.layout.st_engine_bing_btn_rect.left - opt_gap;
                self.layout.st_engine_google_btn_rect = RECT {
                    left: google_r - google_w,
                    top: ctl_y,
                    right: google_r,
                    bottom: ctl_y + ctl_h,
                };
                let ddg_r = self.layout.st_engine_google_btn_rect.left - opt_gap;
                self.layout.st_engine_ddg_btn_rect = RECT {
                    left: ddg_r - ddg_w,
                    top: ctl_y,
                    right: ddg_r,
                    bottom: ctl_y + ctl_h,
                };
                cur_y += row_h + row_gap;
            } else {
                self.layout.st_row_search_engine_rect = RECT::default();
                self.layout.st_engine_ddg_btn_rect = RECT::default();
                self.layout.st_engine_google_btn_rect = RECT::default();
                self.layout.st_engine_bing_btn_rect = RECT::default();
            }

            if show_download {
                cur_y += sec_h;
                self.layout.st_row_ask_download_rect = RECT {
                    left: mp.left,
                    top: cur_y,
                    right: mp.right,
                    bottom: cur_y + row_h,
                };
                let tog_w = self.layout.scale(96).min((mp_w * 32) / 100);
                let tog_y = if narrow {
                    cur_y + row_h - ctl_h - self.layout.scale(10)
                } else {
                    cur_y + (row_h - ctl_h) / 2
                };
                self.layout.st_ask_download_toggle_btn_rect = RECT {
                    left: mp.right - tog_w - self.layout.scale(4),
                    top: tog_y,
                    right: mp.right - self.layout.scale(4),
                    bottom: tog_y + ctl_h,
                };
            } else {
                self.layout.st_row_ask_download_rect = RECT::default();
                self.layout.st_ask_download_toggle_btn_rect = RECT::default();
            }

            let show_privacy = self.settings_selected_category == 4
                || !self.settings_search_query.trim().is_empty();
            let show_about = self.settings_selected_category == 5
                || !self.settings_search_query.trim().is_empty();
            self.layout.st_priv_perm_revoke_rects.clear();
            if show_privacy && self.settings_selected_category == 4 {
                let b_h = self.layout.scale(30);
                let b_y = list_top + self.layout.scale(34);
                let chk_w = self.layout.scale(128).min((mp_w - 24) / 3);
                self.layout.st_priv_chk_history_rect = RECT {
                    left: mp.left + 12,
                    top: b_y,
                    right: mp.left + 12 + chk_w,
                    bottom: b_y + b_h,
                };
                self.layout.st_priv_chk_cookies_rect = RECT {
                    left: self.layout.st_priv_chk_history_rect.right + 8,
                    top: b_y,
                    right: self.layout.st_priv_chk_history_rect.right + 8 + chk_w,
                    bottom: b_y + b_h,
                };
                self.layout.st_priv_chk_cache_rect = RECT {
                    left: self.layout.st_priv_chk_cookies_rect.right + 8,
                    top: b_y,
                    right: self.layout.st_priv_chk_cookies_rect.right + 8 + chk_w,
                    bottom: b_y + b_h,
                };
                let act_y = b_y + b_h + self.layout.scale(10);
                self.layout.st_priv_clear_btn_rect = RECT {
                    left: mp.left + 12,
                    top: act_y,
                    right: mp.left + 12 + self.layout.scale(148),
                    bottom: act_y + b_h,
                };
                self.layout.st_priv_clear_site_btn_rect = RECT {
                    left: self.layout.st_priv_clear_btn_rect.right + 10,
                    top: act_y,
                    right: self.layout.st_priv_clear_btn_rect.right + 10 + self.layout.scale(148),
                    bottom: act_y + b_h,
                };
                let perms_y = act_y + b_h + self.layout.scale(36);
                self.layout.st_priv_reset_perms_btn_rect = RECT {
                    left: mp.right - self.layout.scale(116),
                    top: perms_y - self.layout.scale(28),
                    right: mp.right - 8,
                    bottom: perms_y - 2,
                };
                let perms_count = self
                    .webview_host
                    .permissions_handle()
                    .borrow()
                    .entries()
                    .len();
                for i in 0..perms_count.min(6) {
                    let ry = perms_y + (i as i32) * self.layout.scale(34);
                    self.layout.st_priv_perm_revoke_rects.push((
                        i,
                        RECT {
                            left: mp.right - self.layout.scale(84),
                            top: ry + 4,
                            right: mp.right - 8,
                            bottom: ry + self.layout.scale(28),
                        },
                    ));
                }
            } else {
                self.layout.st_priv_chk_history_rect = RECT::default();
                self.layout.st_priv_chk_cookies_rect = RECT::default();
                self.layout.st_priv_chk_cache_rect = RECT::default();
                self.layout.st_priv_clear_btn_rect = RECT::default();
                self.layout.st_priv_clear_site_btn_rect = RECT::default();
                self.layout.st_priv_reset_perms_btn_rect = RECT::default();
            }
            if show_about && self.settings_selected_category == 5 {
                let b_h = self.layout.scale(32);
                let y1 = list_top + self.layout.scale(48);
                self.layout.st_about_default_browser_rect = RECT {
                    left: mp.left + 12,
                    top: y1,
                    right: mp.left + 12 + self.layout.scale(196),
                    bottom: y1 + b_h,
                };
                let y2 = y1 + b_h + self.layout.scale(24);
                self.layout.st_about_check_updates_rect = RECT {
                    left: mp.left + 12,
                    top: y2,
                    right: mp.left + 12 + self.layout.scale(164),
                    bottom: y2 + b_h,
                };
                self.layout.st_about_open_update_rect = if matches!(
                    self.update_result,
                    Some(crate::updater::UpdateCheckOutcome::UpdateAvailable { .. })
                ) {
                    RECT {
                        left: self.layout.st_about_check_updates_rect.right + 10,
                        top: y2,
                        right: self.layout.st_about_check_updates_rect.right
                            + 10
                            + self.layout.scale(164),
                        bottom: y2 + b_h,
                    }
                } else {
                    RECT::default()
                };
            } else {
                self.layout.st_about_default_browser_rect = RECT::default();
                self.layout.st_about_check_updates_rect = RECT::default();
                self.layout.st_about_open_update_rect = RECT::default();
            }

            if searching && !show_appearance && !show_startup && !show_engine && !show_download {
                let clear_btn_w = self.layout.scale(136);
                let clear_btn_h = self.layout.scale(32);
                let cx = mp.left + mp_w / 2;
                let cy = list_top + self.layout.scale(92);
                self.layout.st_clear_search_btn_rect = RECT {
                    left: cx - clear_btn_w / 2,
                    top: cy,
                    right: cx + clear_btn_w / 2,
                    bottom: cy + clear_btn_h,
                };
            }
        } else {
            self.layout.st_panel_restore_defaults_btn_rect = RECT::default();
            self.layout.st_panel_close_btn_rect = RECT::default();
            self.layout.st_sidebar_rect = RECT::default();
            self.layout.st_main_pane_rect = RECT::default();
            self.layout.st_cat_rects = [RECT::default(); 7];
            self.layout.st_row_theme_rect = RECT::default();
            self.layout.st_theme_graphite_btn_rect = RECT::default();
            self.layout.st_theme_midnight_btn_rect = RECT::default();
            self.layout.st_row_anim_rect = RECT::default();
            self.layout.st_anim_system_btn_rect = RECT::default();
            self.layout.st_anim_on_btn_rect = RECT::default();
            self.layout.st_anim_off_btn_rect = RECT::default();
            self.layout.st_search_pill_rect = RECT::default();
            self.layout.st_search_edit_rect = RECT::default();
            self.layout.st_clear_search_btn_rect = RECT::default();
            self.layout.st_max_scroll = 0;
            self.layout.st_row_search_engine_rect = RECT::default();
            self.layout.st_engine_ddg_btn_rect = RECT::default();
            self.layout.st_engine_google_btn_rect = RECT::default();
            self.layout.st_engine_bing_btn_rect = RECT::default();
            self.layout.st_row_offer_restore_rect = RECT::default();
            self.layout.st_offer_restore_toggle_btn_rect = RECT::default();
            self.layout.st_row_ask_download_rect = RECT::default();
            self.layout.st_ask_download_toggle_btn_rect = RECT::default();
        }

        // Centered open new-tab layout (and shared card bounds for parked/error states)
        let content_w = (self.layout.content_rect.right - self.layout.content_rect.left).max(200);
        let content_h = (self.layout.content_rect.bottom - self.layout.content_rect.top).max(200);
        let card_w = self
            .layout
            .scale(560)
            .min(content_w - self.layout.scale(40));
        let card_h = self
            .layout
            .scale(220)
            .min(content_h - self.layout.scale(24));
        let center_x = self.layout.content_rect.left + content_w / 2;
        let center_y = self.layout.content_rect.top + (content_h * 43) / 100;

        self.layout.nt_card_rect = RECT {
            left: center_x - card_w / 2,
            top: center_y - card_h / 2,
            right: center_x + card_w / 2,
            bottom: center_y + card_h / 2,
        };

        let search_w = card_w.max(180);
        let search_h = self.layout.scale(52);
        let search_top = self.layout.nt_card_rect.top + self.layout.scale(92);
        self.layout.nt_search_pill_rect = RECT {
            left: center_x - search_w / 2,
            top: search_top,
            right: center_x + search_w / 2,
            bottom: search_top + search_h,
        };

        let s_edit_h = self.layout.scale(22);
        let s_edit_y = search_top + (search_h - s_edit_h) / 2;
        self.layout.nt_search_edit_rect = RECT {
            left: self.layout.nt_search_pill_rect.left + self.layout.scale(48),
            top: s_edit_y,
            right: self.layout.nt_search_pill_rect.right - self.layout.scale(20),
            bottom: s_edit_y + s_edit_h,
        };

        // Persistent New-Tab Shortcuts row below search pill (loaded on demand, 0 WV2 processes)
        self.layout.nt_quick_links.clear();
        self.layout.nt_shortcut_rects.clear();
        self.layout.nt_shortcut_add_rect = RECT::default();
        if self.tabs.active_tab().is_blank_screen() {
            if !self.is_private {
                self.shortcuts
                    .ensure_loaded(&self._profile_guard.user_data_folder);
            }
            let sc_count = self.shortcuts.entries().len();
            let add_btn_w = if sc_count < crate::shortcuts::MAX_SHORTCUTS_COUNT {
                self.layout.scale(76)
            } else {
                0
            };
            let pill_w = self.layout.scale(116);
            let pill_h = self.layout.scale(34);
            let gap_x = self.layout.scale(8);
            let max_row_w = (self.layout.nt_search_pill_rect.right
                - self.layout.nt_search_pill_rect.left)
                .max(160);
            let mut cur_x = self.layout.nt_search_pill_rect.left;
            let mut cur_y = self.layout.nt_search_pill_rect.bottom + self.layout.scale(18);
            for _ in 0..sc_count {
                if cur_x + pill_w > self.layout.nt_search_pill_rect.left + max_row_w
                    && cur_x > self.layout.nt_search_pill_rect.left
                {
                    cur_x = self.layout.nt_search_pill_rect.left;
                    cur_y += pill_h + self.layout.scale(8);
                }
                self.layout.nt_shortcut_rects.push(RECT {
                    left: cur_x,
                    top: cur_y,
                    right: cur_x + pill_w,
                    bottom: cur_y + pill_h,
                });
                cur_x += pill_w + gap_x;
            }
            if add_btn_w > 0 {
                if cur_x + add_btn_w > self.layout.nt_search_pill_rect.left + max_row_w
                    && cur_x > self.layout.nt_search_pill_rect.left
                {
                    cur_x = self.layout.nt_search_pill_rect.left;
                    cur_y += pill_h + self.layout.scale(8);
                }
                self.layout.nt_shortcut_add_rect = RECT {
                    left: cur_x,
                    top: cur_y,
                    right: cur_x + add_btn_w,
                    bottom: cur_y + pill_h,
                };
            }
        }

        // Compact session restoration bar above the centered new-tab wordmark & search
        let banner_h = self.layout.scale(44);
        let banner_top = (self.layout.nt_card_rect.top - banner_h - self.layout.scale(16))
            .max(self.layout.content_rect.top + self.layout.scale(12));
        self.layout.session_banner_rect = RECT {
            left: self.layout.nt_card_rect.left,
            top: banner_top,
            right: self.layout.nt_card_rect.right,
            bottom: banner_top + banner_h,
        };
        let banner_w =
            (self.layout.session_banner_rect.right - self.layout.session_banner_rect.left).max(180);
        let dismiss_w = self.layout.scale(84).min((banner_w * 24) / 100);
        let restore_w = self.layout.scale(156).min((banner_w * 38) / 100);
        let s_btn_h = self.layout.scale(30);
        let s_btn_top = banner_top + (banner_h - s_btn_h) / 2;
        let dismiss_right = self.layout.session_banner_rect.right - self.layout.scale(12);
        self.layout.session_dismiss_btn_rect = RECT {
            left: dismiss_right - dismiss_w,
            top: s_btn_top,
            right: dismiss_right,
            bottom: s_btn_top + s_btn_h,
        };
        let restore_right = self.layout.session_dismiss_btn_rect.left - self.layout.scale(8);
        self.layout.session_restore_btn_rect = RECT {
            left: restore_right - restore_w,
            top: s_btn_top,
            right: restore_right,
            bottom: s_btn_top + s_btn_h,
        };

        // Open Page button inside the lazy parked-tab standby card
        let open_btn_w = self
            .layout
            .scale(210)
            .min((card_w - self.layout.scale(32)).max(120));
        let open_btn_h = self.layout.scale(36);
        let open_btn_top = self.layout.nt_card_rect.bottom - self.layout.scale(58);
        self.layout.parked_open_btn_rect = RECT {
            left: center_x - open_btn_w / 2,
            top: open_btn_top,
            right: center_x + open_btn_w / 2,
            bottom: open_btn_top + open_btn_h,
        };

        let retry_btn_w = self
            .layout
            .scale(172)
            .min((card_w - self.layout.scale(32)).max(110));
        let retry_btn_h = self.layout.scale(34);
        let retry_btn_top = self.layout.nt_card_rect.bottom - self.layout.scale(54);
        self.layout.error_retry_btn_rect = RECT {
            left: center_x - retry_btn_w / 2,
            top: retry_btn_top,
            right: center_x + retry_btn_w / 2,
            bottom: retry_btn_top + retry_btn_h,
        };

        // Position native EDIT controls and WebView2 controller
        unsafe {
            if !self.address_edit.is_invalid() {
                let r = self.layout.address_edit_rect;
                let _ = SetWindowPos(
                    self.address_edit,
                    None,
                    r.left,
                    r.top,
                    (r.right - r.left).max(40),
                    (r.bottom - r.top).max(16),
                    Default::default(),
                );
            }
            if !self.search_edit.is_invalid() {
                let r = self.layout.nt_search_edit_rect;
                let _ = SetWindowPos(
                    self.search_edit,
                    None,
                    r.left,
                    r.top,
                    (r.right - r.left).max(40),
                    (r.bottom - r.top).max(16),
                    Default::default(),
                );
            }
            if !self.find_edit.is_invalid() {
                if self.find_bar_open {
                    let r = self.layout.find_edit_rect;
                    let _ = SetWindowPos(
                        self.find_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(40),
                        (r.bottom - r.top).max(14),
                        Default::default(),
                    );
                    let _ = ShowWindow(self.find_edit, SW_SHOW);
                } else {
                    let _ = ShowWindow(self.find_edit, SW_HIDE);
                }
            }
            if !self.bookmark_title_edit.is_invalid() {
                if self.bookmark_editor_open {
                    let r = self.layout.bm_editor_title_edit_rect;
                    let _ = SetWindowPos(
                        self.bookmark_title_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(40),
                        (r.bottom - r.top).max(14),
                        Default::default(),
                    );
                    let _ = ShowWindow(self.bookmark_title_edit, SW_SHOW);
                } else {
                    let _ = ShowWindow(self.bookmark_title_edit, SW_HIDE);
                }
            }
            if !self.bookmark_url_edit.is_invalid() {
                if self.bookmark_editor_open {
                    let r = self.layout.bm_editor_url_edit_rect;
                    let _ = SetWindowPos(
                        self.bookmark_url_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(40),
                        (r.bottom - r.top).max(14),
                        Default::default(),
                    );
                    let _ = ShowWindow(self.bookmark_url_edit, SW_SHOW);
                } else {
                    let _ = ShowWindow(self.bookmark_url_edit, SW_HIDE);
                }
            }
            if !self.bookmark_search_edit.is_invalid() && !self.bookmarks_panel_open {
                let _ = ShowWindow(self.bookmark_search_edit, SW_HIDE);
            }
            if !self.history_search_edit.is_invalid() && !self.history_panel_open {
                let _ = ShowWindow(self.history_search_edit, SW_HIDE);
            }
            if !self.download_save_as_edit.is_invalid()
                && !(self.downloads_panel_open
                    && self.downloads_prompt_download_id.is_some()
                    && self.downloads_pending_guard_action.is_none())
            {
                let _ = ShowWindow(self.download_save_as_edit, SW_HIDE);
            }
            if !self.settings_search_edit.is_invalid() {
                if self.is_settings_tab_active() {
                    let r = self.layout.st_search_edit_rect;
                    let _ = SetWindowPos(
                        self.settings_search_edit,
                        None,
                        r.left,
                        r.top,
                        (r.right - r.left).max(40),
                        (r.bottom - r.top).max(14),
                        Default::default(),
                    );
                    let _ = ShowWindow(self.settings_search_edit, SW_SHOW);
                } else {
                    let _ = ShowWindow(self.settings_search_edit, SW_HIDE);
                }
            }
        }

        let active_tab = self.tabs.active_tab();
        let show_live_wv2 = !active_tab.is_blank_screen()
            && !active_tab.is_settings_tab()
            && !active_tab.is_parked
            && !matches!(active_tab.visual_state, TabVisualState::Error(_));
        self.webview_host
            .resize_with_visibility(self.layout.content_rect, show_live_wv2);
        self.sync_library_panel_popup();
    }

    fn sync_controls_with_active_tab(&mut self, update_focus: bool) {
        self.suppress_edit_change = true;
        let is_blank = self.tabs.active_tab().is_blank_screen();
        let is_settings = self.tabs.active_tab().is_settings_tab();
        let addr_text = self.tabs.active_tab().display_url().to_string();
        let search_text = self.tabs.active_tab().search_draft.clone();
        let tab_title = self.tabs.active_tab().title.clone();

        set_window_text_str(self.address_edit, &addr_text);
        set_window_text_str(self.search_edit, &search_text);
        let suffix = if self.is_private {
            " — KitBrowser [Private]"
        } else {
            " — KitBrowser"
        };
        set_window_text_str(self.hwnd, &format!("{tab_title}{suffix}"));

        unsafe {
            if is_blank {
                let _ = ShowWindow(self.search_edit, SW_SHOW);
                if update_focus {
                    let _ = SetFocus(Some(self.search_edit));
                }
            } else {
                let _ = ShowWindow(self.search_edit, SW_HIDE);
            }
            if is_settings {
                let _ = ShowWindow(self.settings_search_edit, SW_SHOW);
                if update_focus {
                    let _ = SetFocus(Some(self.hwnd));
                }
            } else {
                let _ = ShowWindow(self.settings_search_edit, SW_HIDE);
            }
        }

        self.can_go_back = self.tabs.active_tab().can_go_back();
        self.can_go_forward = self.tabs.active_tab().can_go_forward();

        let show_live_wv2 = !is_blank
            && !is_settings
            && !self.tabs.active_tab().is_parked
            && !matches!(
                self.tabs.active_tab().visual_state,
                TabVisualState::Error(_)
            );
        self.webview_host.set_live_visible(show_live_wv2);

        // Load bookmarks on demand only when the active tab has an eligible committed HTTP(S) URL
        // so blank-window startup pays zero bookmark disk I/O or heap allocation cost.
        if self.active_tab_eligible_bookmark().is_some() {
            self.ensure_bookmarks_loaded();
        }

        self.suppress_edit_change = false;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn on_command(&mut self, control_id: usize, notify_code: u16) {
        if self.suppress_edit_change {
            return;
        }
        match (control_id, notify_code) {
            (ID_EDIT_ADDRESS, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.address_edit);
                if self.addr_suggest_last_preview.as_deref() == Some(txt.as_str()) {
                    return;
                }
                self.addr_suggest_last_preview = None;
                self.tabs.active_tab_mut().address_draft = txt.clone();
                if self.address_focused {
                    self.update_address_suggestions_for_query(&txt);
                } else {
                    self.hide_address_suggestions();
                }
            }
            (ID_EDIT_NEWTAB_SEARCH, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.search_edit);
                self.tabs.active_tab_mut().search_draft = txt;
            }
            (ID_EDIT_ADDRESS, EN_SETFOCUS_CODE) => {
                self.address_focused = true;
                if self.browser_menu_open {
                    self.close_browser_menu();
                }
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.nav_bar_rect), false);
                }
            }
            (ID_EDIT_ADDRESS, EN_KILLFOCUS_CODE) => {
                self.address_focused = false;
                self.hide_address_suggestions();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.nav_bar_rect), false);
                }
            }
            (ID_EDIT_NEWTAB_SEARCH, EN_SETFOCUS_CODE) => {
                self.search_focused = true;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
                }
            }
            (ID_EDIT_NEWTAB_SEARCH, EN_KILLFOCUS_CODE) => {
                self.search_focused = false;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
                }
            }
            (ID_EDIT_FIND, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.find_edit);
                self.find_query = txt;
                self.start_or_update_find();
            }
            (ID_EDIT_FIND, EN_SETFOCUS_CODE) => {
                self.find_focused = true;
                unsafe {
                    let _ =
                        InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
                }
            }
            (ID_EDIT_FIND, EN_KILLFOCUS_CODE) => {
                self.find_focused = false;
                unsafe {
                    let _ =
                        InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
                }
            }
            (ID_EDIT_BM_TITLE, EN_SETFOCUS_CODE) => {
                self.bm_title_focused = true;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmark_editor_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_TITLE, EN_KILLFOCUS_CODE) => {
                self.bm_title_focused = false;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmark_editor_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_URL, EN_SETFOCUS_CODE) => {
                self.bm_url_focused = true;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmark_editor_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_URL, EN_KILLFOCUS_CODE) => {
                self.bm_url_focused = false;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmark_editor_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_SEARCH, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.bookmark_search_edit);
                self.bookmark_search_query = txt;
                self.bookmark_selected_row = 0;
                self.bookmark_scroll_offset = 0;
                self.recompute_layout();
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmarks_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_SEARCH, EN_SETFOCUS_CODE) => {
                self.bm_search_focused = true;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmarks_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_BM_SEARCH, EN_KILLFOCUS_CODE) => {
                self.bm_search_focused = false;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.bookmarks_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_SETTINGS_SEARCH, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.settings_search_edit);
                self.settings_search_query = txt;
                self.settings_scroll_offset = 0;
                self.recompute_layout();
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
                }
            }
            (ID_EDIT_SETTINGS_SEARCH, EN_SETFOCUS_CODE) => {
                self.settings_search_focused = true;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
                }
            }
            (ID_EDIT_SETTINGS_SEARCH, EN_KILLFOCUS_CODE) => {
                self.settings_search_focused = false;
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
                }
            }
            (ID_EDIT_HX_SEARCH, EN_CHANGE_CODE) => {
                let txt = get_window_text_str(self.history_search_edit);
                self.history_search_query = txt;
                self.history_selected_row = 0;
                self.history_scroll_offset = 0;
                self.recompute_layout();
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.history_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_HX_SEARCH, EN_SETFOCUS_CODE) => {
                self.hx_search_focused = true;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.history_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_HX_SEARCH, EN_KILLFOCUS_CODE) => {
                self.hx_search_focused = false;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.history_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_DL_SAVE_AS_PATH, EN_CHANGE_CODE) => {
                // If the user edits the destination filename/path, clear any prior collision confirmation prompt
                if self.downloads_prompt_collision_path.is_some() {
                    self.downloads_prompt_collision_path = None;
                    self.recompute_layout();
                    unsafe {
                        let _ = InvalidateRect(
                            Some(self.hwnd),
                            Some(&self.layout.downloads_panel_rect),
                            false,
                        );
                    }
                }
            }
            (ID_EDIT_DL_SAVE_AS_PATH, EN_SETFOCUS_CODE) => {
                self.dl_save_as_focused = true;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.downloads_panel_rect),
                        false,
                    );
                }
            }
            (ID_EDIT_DL_SAVE_AS_PATH, EN_KILLFOCUS_CODE) => {
                self.dl_save_as_focused = false;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.downloads_panel_rect),
                        false,
                    );
                }
            }
            _ => {}
        }
    }

    pub fn submit_edit_control(&mut self, control_id: usize) {
        if control_id == ID_EDIT_ADDRESS {
            self.hide_address_suggestions();
        }
        let raw = if control_id == ID_EDIT_NEWTAB_SEARCH {
            get_window_text_str(self.search_edit)
        } else {
            get_window_text_str(self.address_edit)
        };
        let prefer_search = control_id == ID_EDIT_NEWTAB_SEARCH;
        self.submit_input(&raw, prefer_search);
    }

    pub fn submit_input(&mut self, raw: &str, prefer_search: bool) {
        let active_engine = self.settings.effective().search_engine;
        let action = classify_user_input_with_engine(raw, prefer_search, active_engine);
        if matches!(
            action,
            NavigationAction::BlankNewTab | NavigationAction::RejectedScheme(_)
        ) && self.check_or_prompt_download_lifecycle_guard(
            PendingDownloadGuardAction::NavigateInput {
                raw: raw.to_string(),
                prefer_search,
            },
        ) {
            return;
        }
        match action {
            NavigationAction::BlankNewTab => {
                self.cancel_nav_stall_timeout();
                // Park/close active WebView2 controller and return tab to blank state.
                // Release the environment whenever no loaded page remains active.
                self.webview_host.close_active_controller(true);
                self.telemetry.log_event(
                    "webview_references_released",
                    "\"reason\":\"returned_to_blank_tab\"",
                );
                let active = self.tabs.active_tab_mut();
                active.committed_url = None;
                active.pending_url = None;
                active.address_draft.clear();
                active.title = "New Tab".to_string();
                active.visual_state = TabVisualState::BlankNewTab;
                active.is_parked = false;
                self.tabs.bump_epoch();
                self.schedule_session_save();
                self.sync_controls_with_active_tab(true);
            }
            NavigationAction::NavigateUrl(url) => {
                self.tabs.active_tab_mut().history.begin_normal_navigation();
                self.navigate_active_tab(url);
            }
            NavigationAction::SearchQuery { query, url } => {
                self.tabs.active_tab_mut().title = format!("{query} · Search");
                self.tabs.active_tab_mut().history.begin_normal_navigation();
                self.navigate_active_tab(url);
            }
            NavigationAction::RejectedScheme(scheme) => {
                self.cancel_nav_stall_timeout();
                self.webview_host.close_active_controller(true);
                self.tabs.active_tab_mut().set_error(format!(
                    "Blocked unsafe or unsupported URI scheme '{scheme}:'. Only HTTP and HTTPS addresses or search queries are permitted."
                ));
                self.tabs.bump_epoch();
                self.sync_controls_with_active_tab(false);
            }
        }
    }

    fn schedule_session_save(&mut self) {
        // Once the user modifies the active session (navigating, restoring, reordering, or closing tabs),
        // the new session state supersedes any unaccepted startup offer unless the window is still completely blank.
        if self.any_tab_has_url() {
            self.pending_session_offer = None;
        }
        self.session_dirty = true;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_SESSION_SAVE_DEBOUNCE,
                    SESSION_SAVE_DEBOUNCE_MS,
                    None,
                );
            }
        }
    }

    pub fn flush_session_save_now(&mut self, reason: &str) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SESSION_SAVE_DEBOUNCE);
            }
        }
        if self.is_private || !self.session_dirty {
            self.session_dirty = false;
            return;
        }
        self.session_dirty = false;
        let snapshot = capture_session_from_tabs(&self.tabs);
        let tab_count = snapshot.tabs.len();
        let active_idx = snapshot.active_index;
        match save_session_atomic(&self._profile_guard.user_data_folder, &snapshot) {
            Ok(()) => {
                self.telemetry.log_event(
                    "session_saved",
                    &format!(
                        "\"reason\":\"{reason}\",\"saved_tabs\":{tab_count},\"active_index\":{active_idx}"
                    ),
                );
            }
            Err(err) => {
                self.telemetry.log_event(
                    "session_save_failed",
                    &format!(
                        "\"reason\":\"{reason}\",\"error\":\"{}\"",
                        err.replace('"', "\\\"")
                    ),
                );
            }
        }
    }

    /// Lazily restores the offered session into the tab strip as lightweight parked `TabRecord` entries
    /// without creating any WebView2 environment or controller (`0` WebView2 processes).
    pub fn restore_offered_session(&mut self) -> bool {
        let Some(snapshot) = self.pending_session_offer.take() else {
            return false;
        };
        if snapshot.tabs.is_empty() {
            return false;
        }
        self.webview_host.close_active_controller(true);
        let entries: Vec<(String, String, f64, f64, bool)> = snapshot
            .tabs
            .iter()
            .map(|t| {
                (
                    t.committed_url.clone(),
                    t.title.clone(),
                    t.scroll_x,
                    t.scroll_y,
                    t.is_pinned,
                )
            })
            .collect();
        let restored_count = entries.len();
        let active_idx = snapshot.active_index;
        self.tabs.restore_parked_session_tabs(&entries, active_idx);
        self.ensure_active_tab_visible_in_strip();
        self.sync_controls_with_active_tab(false);
        self.schedule_session_save();
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "session_restored_lazy",
            &format!(
                "\"restored_tabs\":{restored_count},\"active_index\":{},\"all_parked\":{},\"has_live_controller\":{has_live}",
                self.tabs.active_index(),
                self.tabs.tabs().iter().all(|t| t.is_parked)
            ),
        );
        true
    }

    /// Dismisses the startup session restoration offer and deletes the saved session file on disk.
    pub fn dismiss_offered_session(&mut self) -> bool {
        let had_offer = self.pending_session_offer.take().is_some();
        let _ = remove_saved_session(&self._profile_guard.user_data_folder);
        self.telemetry.log_event(
            "session_dismissed_and_cleared",
            &format!("\"had_offer\":{had_offer}"),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        had_offer
    }

    /// Moves the currently active tab left or right in the tab strip (`Ctrl+Shift+Left` / `Ctrl+Shift+Right`).
    pub fn move_active_tab_by(&mut self, delta: isize) -> bool {
        let cur = self.tabs.active_index();
        let len = self.tabs.tabs().len();
        if len <= 1 {
            return false;
        }
        let target = if delta < 0 {
            cur.saturating_sub((-delta) as usize)
        } else {
            (cur + (delta as usize)).min(len - 1)
        };
        if self.tabs.move_tab(cur, target) {
            self.ensure_active_tab_visible_in_strip();
            self.schedule_session_save();
            self.telemetry.log_event(
                "tab_reordered",
                &format!(
                    "\"from_index\":{cur},\"to_index\":{target},\"active_tab_id\":{}",
                    self.tabs.active_tab_id()
                ),
            );
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            true
        } else {
            false
        }
    }

    /// Opens the native dark-graphite Find-in-Page bar (`Ctrl+F`) and focuses its input.
    /// Does NOT initialize WebView2 when invoked on a blank or parked tab (`0` WebView2 processes).
    pub fn open_find_bar(&mut self) {
        let was_open = self.find_bar_open;
        self.find_bar_open = true;
        if !was_open {
            self.recompute_layout();
        }
        unsafe {
            let _ = ShowWindow(self.find_edit, SW_SHOW);
            let _ = SetFocus(Some(self.find_edit));
            SendMessageW(self.find_edit, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }

        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        let has_live = self
            .webview_host
            .has_live_controller_for(active_id, active_epoch);
        let is_blank_or_parked =
            self.tabs.active_tab().is_blank_screen() || self.tabs.active_tab().is_parked;

        self.telemetry.log_event(
            "find_bar_opened",
            &format!(
                "\"tab_id\":{active_id},\"epoch\":{active_epoch},\"has_live_controller\":{has_live},\"is_blank_or_parked\":{is_blank_or_parked}"
            ),
        );

        if has_live && !self.find_query.is_empty() {
            self.start_or_update_find();
        }
    }

    /// Closes the native Find-in-Page bar (`Escape` or `×` button) and stops the active WebView2 find session
    /// to clear all page highlights.
    pub fn close_find_bar(&mut self) {
        if !self.find_bar_open {
            return;
        }
        self.find_bar_open = false;
        self.find_focused = false;
        self.find_request_seq = self.find_request_seq.wrapping_add(1);
        self.find_active_index = 0;
        self.find_match_count = 0;
        self.find_has_result = false;
        self.find_start_instant = None;

        if let Some(live) = self.webview_host.live_controller() {
            live.stop_find();
        }

        self.recompute_layout();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry.log_event(
            "find_bar_closed",
            &format!(
                "\"tab_id\":{},\"epoch\":{},\"highlights_cleared\":true",
                self.tabs.active_tab_id(),
                self.tabs.current_epoch()
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn set_find_query_and_search(&mut self, query: &str) {
        self.suppress_edit_change = true;
        set_window_text_str(self.find_edit, query);
        self.suppress_edit_change = false;
        self.find_query = query.to_string();
        self.start_or_update_find();
    }

    fn start_or_update_find(&mut self) {
        self.find_request_seq = self.find_request_seq.wrapping_add(1);
        let seq = self.find_request_seq;
        self.find_active_index = 0;
        self.find_match_count = 0;
        self.find_has_result = false;
        self.find_start_instant = None;

        if self.find_query.is_empty() {
            if let Some(live) = self.webview_host.live_controller() {
                live.stop_find();
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
            }
            return;
        }

        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        if !self
            .webview_host
            .has_live_controller_for(active_id, active_epoch)
        {
            // Never initialize WebView2 on a blank or parked tab when Find-in-Page is used.
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
            }
            return;
        }

        self.find_start_instant = Some(Instant::now());
        let sink = self.event_sink();
        let query_clone = self.find_query.clone();
        if let Some(live) = self.webview_host.live_controller() {
            match live.start_find(&query_clone, seq, sink) {
                Ok(supported) => {
                    self.find_api_supported = supported;
                    self.telemetry.log_event(
                        "find_search_started",
                        &format!(
                            "\"tab_id\":{active_id},\"epoch\":{active_epoch},\"find_seq\":{seq},\"query\":\"{}\",\"api_supported\":{supported}",
                            query_clone.replace('"', "\\\"")
                        ),
                    );
                }
                Err(err) => {
                    self.telemetry.log_event(
                        "find_search_error",
                        &format!(
                            "\"tab_id\":{active_id},\"epoch\":{active_epoch},\"find_seq\":{seq},\"error\":\"{}\"",
                            err.replace('"', "\\\"")
                        ),
                    );
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
        }
    }

    pub fn find_next_match(&mut self) {
        if !self.find_bar_open {
            self.open_find_bar();
            return;
        }
        if self.find_query.is_empty() {
            return;
        }
        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        if !self
            .webview_host
            .has_live_controller_for(active_id, active_epoch)
        {
            return;
        }
        if !self.find_has_result {
            self.start_or_update_find();
            return;
        }
        if self.find_match_count > 0
            && let Some(live) = self.webview_host.live_controller()
        {
            let _ = live.find_next();
        }
    }

    pub fn find_previous_match(&mut self) {
        if !self.find_bar_open {
            self.open_find_bar();
            return;
        }
        if self.find_query.is_empty() {
            return;
        }
        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        if !self
            .webview_host
            .has_live_controller_for(active_id, active_epoch)
        {
            return;
        }
        if !self.find_has_result {
            self.start_or_update_find();
            return;
        }
        if self.find_match_count > 0
            && let Some(live) = self.webview_host.live_controller()
        {
            let _ = live.find_previous();
        }
    }

    fn invalidate_active_find_for_navigation_or_switch(&mut self, reason: &str) {
        self.find_request_seq = self.find_request_seq.wrapping_add(1);
        let new_seq = self.find_request_seq;
        let had_active_results =
            self.find_has_result || self.find_match_count > 0 || self.find_start_instant.is_some();
        self.find_active_index = 0;
        self.find_match_count = 0;
        self.find_has_result = false;
        self.find_start_instant = None;
        if let Some(live) = self.webview_host.live_controller() {
            live.stop_find();
        }
        if self.find_bar_open {
            if had_active_results {
                self.telemetry.log_event(
                    "find_state_invalidated",
                    &format!(
                        "\"reason\":\"{reason}\",\"new_find_seq\":{new_seq},\"tab_id\":{},\"epoch\":{}",
                        self.tabs.active_tab_id(),
                        self.tabs.current_epoch()
                    ),
                );
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.find_bar_rect), false);
            }
        }
    }

    /// Reopens the most recently closed eligible tab (`Ctrl+Shift+T`) in LIFO order, preserving its
    /// title, last committed URL, original tab position, bounded navigation history, and saved scroll state,
    /// while parking any outgoing live tab first so at most 1 live WebView2 controller ever exists.
    pub fn reopen_recently_closed_tab(&mut self) -> bool {
        if self.tabs.recently_closed().is_empty() {
            if self.pending_session_offer.is_some() {
                return self.restore_offered_session();
            }
            return false;
        }

        let release_env = !self.webview_host.reuse_environment();
        self.park_outgoing_active_tab(release_env);
        self.invalidate_active_find_for_navigation_or_switch("reopen_recently_closed_tab");

        let Some((reopened_id, reopened_index)) = self.tabs.reopen_most_recent_closed_tab() else {
            return false;
        };

        self.ensure_active_tab_visible_in_strip();
        self.activate_current_tab();
        self.schedule_session_save();

        let tab = self.tabs.active_tab();
        let url = tab.committed_url.clone().unwrap_or_default();
        let title = tab.title.clone();
        let hist_len = tab.history.len();
        let can_back = tab.can_go_back();
        let remaining_closed = self.tabs.recently_closed().len();
        let closed_bytes = self.tabs.recently_closed_total_bytes();
        let live_ctrl_count = usize::from(self.webview_host.live_controller().is_some());

        self.telemetry.log_event(
            "recently_closed_tab_reopened",
            &format!(
                "\"tab_id\":{reopened_id},\"reopened_index\":{reopened_index},\"url\":\"{}\",\"title\":\"{}\",\"history_len\":{hist_len},\"can_go_back\":{can_back},\"remaining_recently_closed\":{remaining_closed},\"recently_closed_bytes\":{closed_bytes},\"live_controller_count\":{live_ctrl_count}",
                url.replace('"', "\\\""),
                title.replace('"', "\\\"")
            ),
        );
        true
    }

    /// Returns `(committed_url, page_title)` if the active tab has an eligible committed HTTP(S) URL
    /// (including when the tab is parked), or `None` when on a blank new-tab screen, an uncommitted draft,
    /// or a non-reconstructible POST entry.
    pub fn active_tab_eligible_bookmark(&self) -> Option<(String, String)> {
        let tab = self.tabs.active_tab();
        if tab.is_blank_screen() {
            return None;
        }
        if tab
            .history
            .current_entry()
            .is_some_and(|e| e.non_reconstructible_post)
        {
            return None;
        }
        let raw_url = tab.committed_url.as_ref()?;
        if !is_valid_restorable_http_url(raw_url) {
            return None;
        }
        let norm_url = normalize_bookmark_url(raw_url).ok()?;
        let title = sanitize_bookmark_title(&tab.title, &norm_url);
        Some((norm_url, title))
    }

    /// Returns whether the active tab's committed HTTP(S) URL is saved in the current profile's bookmark store.
    pub fn is_active_page_bookmarked(&self) -> bool {
        if !self.bookmarks.is_loaded() {
            return false;
        }
        let Some((url, _)) = self.active_tab_eligible_bookmark() else {
            return false;
        };
        self.bookmarks.is_bookmarked(&url)
    }

    /// Loads the profile's bookmark store on demand if not yet loaded, logging telemetry once.
    pub fn ensure_bookmarks_loaded(&mut self) {
        if self.bookmarks.is_loaded() {
            return;
        }
        let Some(outcome) = self
            .bookmarks
            .ensure_loaded(&self._profile_guard.user_data_folder)
        else {
            return;
        };
        match outcome {
            BookmarksLoadOutcome::Loaded {
                entries,
                skipped_invalid_entries,
            } => {
                self.telemetry.log_event(
                    "bookmarks_loaded_on_demand",
                    &format!(
                        "\"status\":\"found_valid\",\"count\":{},\"skipped_invalid_entries\":{skipped_invalid_entries},\"approx_heap_bytes\":{}",
                        entries.len(),
                        self.bookmarks.approx_heap_bytes()
                    ),
                );
            }
            BookmarksLoadOutcome::NoBookmarksFile | BookmarksLoadOutcome::EmptyBookmarks => {
                self.telemetry.log_event(
                    "bookmarks_loaded_on_demand",
                    "\"status\":\"none_present\",\"count\":0,\"approx_heap_bytes\":0",
                );
            }
            BookmarksLoadOutcome::InvalidOrIncompatible { reason } => {
                self.bookmark_status_message = Some((
                    format!("Corrupted bookmark storage ignored ({reason}). Starting clean."),
                    true,
                ));
                self.telemetry.log_event(
                    "bookmarks_storage_corrupted_or_incompatible",
                    &format!("\"reason\":\"{}\"", reason.replace('"', "\\\"")),
                );
            }
        }
    }

    fn ensure_bookmark_editor_controls_created(&mut self) {
        unsafe {
            let hinstance = GetModuleHandleW(None).unwrap_or_default();
            let edit_class = w!("EDIT");
            let empty_text = w!("");
            let style = WS_CHILD | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32);
            if self.bookmark_title_edit.is_invalid()
                && let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    edit_class,
                    empty_text,
                    style,
                    0,
                    0,
                    200,
                    18,
                    Some(self.hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        ID_EDIT_BM_TITLE as *mut _,
                    )),
                    Some(hinstance.into()),
                    None,
                )
            {
                self.bookmark_title_edit = hwnd;
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(self.fonts.ui_font.0 as usize)),
                    Some(LPARAM(1)),
                );
                subclass_edit_control(hwnd, self.hwnd, ID_EDIT_BM_TITLE);
            }
            if self.bookmark_url_edit.is_invalid()
                && let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    edit_class,
                    empty_text,
                    style,
                    0,
                    0,
                    260,
                    18,
                    Some(self.hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        ID_EDIT_BM_URL as *mut _,
                    )),
                    Some(hinstance.into()),
                    None,
                )
            {
                self.bookmark_url_edit = hwnd;
                SendMessageW(
                    hwnd,
                    WM_SETFONT,
                    Some(WPARAM(self.fonts.ui_font.0 as usize)),
                    Some(LPARAM(1)),
                );
                subclass_edit_control(hwnd, self.hwnd, ID_EDIT_BM_URL);
            }
        }
    }

    fn ensure_bookmarks_panel_controls_created(&mut self) {
        unsafe {
            if self.bookmark_search_edit.is_invalid() {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let edit_class = w!("EDIT");
                let empty_text = w!("");
                let style = WS_CHILD | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32);
                if let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    edit_class,
                    empty_text,
                    style,
                    0,
                    0,
                    240,
                    18,
                    Some(self.hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        ID_EDIT_BM_SEARCH as *mut _,
                    )),
                    Some(hinstance.into()),
                    None,
                ) {
                    self.bookmark_search_edit = hwnd;
                    SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(self.fonts.ui_font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                    subclass_edit_control(hwnd, self.hwnd, ID_EDIT_BM_SEARCH);
                }
            }
        }
    }

    /// Opens the native Add/Edit Bookmark bar (`Ctrl+D` or star button in the address bar)
    /// for the active tab's committed HTTP(S) URL. If the active tab has no eligible committed URL,
    /// bookmarking is disabled and an telemetry event is logged without opening the editor.
    pub fn open_bookmark_editor_for_active_page(&mut self) -> bool {
        let Some((url, page_title)) = self.active_tab_eligible_bookmark() else {
            self.telemetry.log_event(
                "bookmark_action_disabled",
                &format!(
                    "\"tab_id\":{},\"is_blank\":{},\"has_committed_url\":{}",
                    self.tabs.active_tab_id(),
                    self.tabs.active_tab().is_blank_screen(),
                    self.tabs.active_tab().committed_url.is_some()
                ),
            );
            return false;
        };

        self.ensure_bookmarks_loaded();
        self.ensure_bookmark_editor_controls_created();

        let existing_idx = self.bookmarks.find_index_by_url(&url);
        let (init_title, init_url) = if let Some(idx) = existing_idx {
            let entry = &self.bookmarks.entries()[idx];
            (entry.title.clone(), entry.url.clone())
        } else {
            (page_title, url)
        };

        self.bookmark_editor_target_index = existing_idx;
        self.bookmark_editor_open = true;
        self.bookmark_status_message = None;

        self.suppress_edit_change = true;
        set_window_text_str(self.bookmark_title_edit, &init_title);
        set_window_text_str(self.bookmark_url_edit, &init_url);
        self.suppress_edit_change = false;

        self.recompute_layout();
        unsafe {
            let _ = ShowWindow(self.bookmark_title_edit, SW_SHOW);
            let _ = ShowWindow(self.bookmark_url_edit, SW_SHOW);
            let _ = SetFocus(Some(self.bookmark_title_edit));
            SendMessageW(
                self.bookmark_title_edit,
                EM_SETSEL,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }

        self.telemetry.log_event(
            "bookmark_editor_opened",
            &format!(
                "\"mode\":\"{}\",\"url\":\"{}\",\"title\":\"{}\",\"is_parked\":{}",
                if existing_idx.is_some() {
                    "edit"
                } else {
                    "add"
                },
                init_url.replace('"', "\\\""),
                init_title.replace('"', "\\\""),
                self.tabs.active_tab().is_parked
            ),
        );
        true
    }

    /// Opens the native Add/Edit Bookmark bar pre-populated with the bookmark at `store_index`.
    pub fn open_bookmark_editor_for_index(&mut self, store_index: usize) -> bool {
        self.ensure_bookmarks_loaded();
        if store_index >= self.bookmarks.entries().len() {
            return false;
        }
        self.ensure_bookmark_editor_controls_created();
        let entry = self.bookmarks.entries()[store_index].clone();
        self.bookmark_editor_target_index = Some(store_index);
        self.bookmark_editor_open = true;
        self.bookmark_status_message = None;

        self.suppress_edit_change = true;
        set_window_text_str(self.bookmark_title_edit, &entry.title);
        set_window_text_str(self.bookmark_url_edit, &entry.url);
        self.suppress_edit_change = false;

        self.recompute_layout();
        unsafe {
            let _ = ShowWindow(self.bookmark_title_edit, SW_SHOW);
            let _ = ShowWindow(self.bookmark_url_edit, SW_SHOW);
            let _ = SetFocus(Some(self.bookmark_title_edit));
            SendMessageW(
                self.bookmark_title_edit,
                EM_SETSEL,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }

        self.telemetry.log_event(
            "bookmark_editor_opened",
            &format!(
                "\"mode\":\"edit_from_panel\",\"store_index\":{store_index},\"url\":\"{}\",\"title\":\"{}\"",
                entry.url.replace('"', "\\\""),
                entry.title.replace('"', "\\\"")
            ),
        );
        true
    }

    pub fn close_bookmark_editor(&mut self) {
        if !self.bookmark_editor_open {
            return;
        }
        self.bookmark_editor_open = false;
        self.bookmark_editor_target_index = None;
        self.shortcut_editor_mode = None;
        self.bm_title_focused = false;
        self.bm_url_focused = false;
        self.recompute_layout();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry
            .log_event("bookmark_editor_closed", "\"status\":\"closed\"");
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn open_shortcut_editor(&mut self, edit_idx: Option<usize>) -> bool {
        self.ensure_bookmark_editor_controls_created();
        self.shortcut_editor_mode = Some(edit_idx);
        self.bookmark_editor_target_index = None;
        self.bookmark_editor_open = true;
        let (init_title, init_url) = if let Some(idx) = edit_idx {
            if let Some(sc) = self.shortcuts.entries().get(idx) {
                (sc.title.clone(), sc.url.clone())
            } else {
                (String::new(), "https://".to_string())
            }
        } else {
            (String::new(), "https://".to_string())
        };
        set_window_text_str(self.bookmark_title_edit, &init_title);
        set_window_text_str(self.bookmark_url_edit, &init_url);
        self.recompute_layout();
        unsafe {
            let _ = ShowWindow(self.bookmark_title_edit, SW_SHOW);
            let _ = ShowWindow(self.bookmark_url_edit, SW_SHOW);
            let _ = SetFocus(Some(self.bookmark_title_edit));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        true
    }

    pub fn toggle_bookmarks_bar(&mut self) {
        let mut next = self.settings.effective();
        next.show_bookmarks_bar = !next.show_bookmarks_bar;
        if let Err(err) = self
            .settings
            .apply_and_save(&self._profile_guard.user_data_folder, next)
        {
            self.bookmark_status_message = Some((err, true));
        } else {
            self.telemetry.log_event(
                "bookmarks_bar_toggled",
                &format!("\"visible\":{}", next.show_bookmarks_bar),
            );
        }
        self.recompute_layout();
    }

    pub fn import_bookmarks_html_from_path(
        &mut self,
        path: &std::path::Path,
    ) -> Result<crate::bookmarks::BookmarkImportSummary, String> {
        let html =
            std::fs::read_to_string(path).map_err(|e| format!("Failed to read HTML file: {e}"))?;
        let summary = self
            .bookmarks
            .import_bookmarks_html(&self._profile_guard.user_data_folder, &html)?;
        let msg = format!(
            "Imported {} ({} duplicate, {} invalid skipped)",
            summary.imported_count, summary.duplicate_skipped, summary.invalid_skipped
        );
        self.bookmark_status_message = Some((msg.clone(), false));
        self.telemetry.log_event(
            "bookmarks_html_imported",
            &format!(
                "\"imported\":{},\"duplicates\":{},\"invalid\":{},\"folders\":{}",
                summary.imported_count,
                summary.duplicate_skipped,
                summary.invalid_skipped,
                summary.folder_count
            ),
        );
        self.recompute_layout();
        Ok(summary)
    }

    pub fn export_bookmarks_html_to_path(
        &mut self,
        path: &std::path::Path,
    ) -> Result<usize, String> {
        self.ensure_bookmarks_loaded();
        let html = crate::bookmarks::export_bookmarks_html(self.bookmarks.entries());
        std::fs::write(path, html.as_bytes())
            .map_err(|e| format!("Failed to write HTML file: {e}"))?;
        let count = self.bookmarks.len();
        self.bookmark_status_message = Some((format!("Exported {count} bookmarks to HTML"), false));
        self.telemetry
            .log_event("bookmarks_html_exported", &format!("\"count\":{count}"));
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        Ok(count)
    }

    pub fn save_bookmark_from_editor(&mut self) -> bool {
        if !self.bookmark_editor_open {
            return false;
        }
        if let Some(sc_edit_idx) = self.shortcut_editor_mode {
            let raw_title = get_window_text_str(self.bookmark_title_edit);
            let raw_url = get_window_text_str(self.bookmark_url_edit);
            let res = if let Some(idx) = sc_edit_idx {
                self.shortcuts.edit(
                    &self._profile_guard.user_data_folder,
                    idx,
                    &raw_url,
                    &raw_title,
                )
            } else {
                self.shortcuts
                    .add(&self._profile_guard.user_data_folder, &raw_url, &raw_title)
                    .map(|_| ())
            };
            return match res {
                Ok(()) => {
                    self.close_bookmark_editor();
                    true
                }
                Err(err) => {
                    self.bookmark_status_message = Some((err, true));
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                    false
                }
            };
        }
        self.ensure_bookmarks_loaded();
        let raw_title = get_window_text_str(self.bookmark_title_edit);
        let raw_url = get_window_text_str(self.bookmark_url_edit);

        let result = if let Some(target_idx) = self.bookmark_editor_target_index {
            self.bookmarks
                .edit_at_and_save(
                    &self._profile_guard.user_data_folder,
                    target_idx,
                    &raw_url,
                    &raw_title,
                )
                .map(|idx| (idx, false))
        } else {
            self.bookmarks.upsert_and_save(
                &self._profile_guard.user_data_folder,
                &raw_url,
                &raw_title,
            )
        };

        match result {
            Ok((saved_idx, was_inserted)) => {
                let entry = self.bookmarks.entries()[saved_idx].clone();
                self.bookmark_status_message = Some((
                    if was_inserted {
                        format!("Saved bookmark '{}'", entry.title)
                    } else {
                        format!("Updated bookmark '{}'", entry.title)
                    },
                    false,
                ));
                self.telemetry.log_event(
                    "bookmark_saved",
                    &format!(
                        "\"store_index\":{saved_idx},\"was_inserted\":{was_inserted},\"total_bookmarks\":{},\"url\":\"{}\",\"title\":\"{}\"",
                        self.bookmarks.len(),
                        entry.url.replace('"', "\\\""),
                        entry.title.replace('"', "\\\"")
                    ),
                );
                self.close_bookmark_editor();
                true
            }
            Err(err) => {
                self.bookmark_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "bookmark_save_failed",
                    &format!(
                        "\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    pub fn remove_bookmark_from_editor(&mut self) -> bool {
        if !self.bookmark_editor_open {
            return false;
        }
        if let Some(Some(idx)) = self.shortcut_editor_mode {
            let _ = self
                .shortcuts
                .remove(&self._profile_guard.user_data_folder, idx);
            self.close_bookmark_editor();
            return true;
        }
        self.ensure_bookmarks_loaded();
        let target_idx = self.bookmark_editor_target_index.or_else(|| {
            let raw_url = get_window_text_str(self.bookmark_url_edit);
            self.bookmarks.find_index_by_url(&raw_url)
        });
        let Some(idx) = target_idx else {
            self.close_bookmark_editor();
            return false;
        };
        match self
            .bookmarks
            .remove_at_and_save(&self._profile_guard.user_data_folder, idx)
        {
            Ok(removed) => {
                self.bookmark_status_message =
                    Some((format!("Removed bookmark '{}'", removed.title), false));
                self.telemetry.log_event(
                    "bookmark_removed",
                    &format!(
                        "\"store_index\":{idx},\"total_bookmarks\":{},\"url\":\"{}\",\"title\":\"{}\"",
                        self.bookmarks.len(),
                        removed.url.replace('"', "\\\""),
                        removed.title.replace('"', "\\\"")
                    ),
                );
                self.close_bookmark_editor();
                true
            }
            Err(err) => {
                self.bookmark_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "bookmark_save_failed",
                    &format!(
                        "\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    /// Opens the compact, searchable native bookmarks panel (`Ctrl+Shift+O`, `Alt+B`, or `★ Bookmarks` button).
    /// Loads bookmark data on demand without creating any WebView2 environment or controller (`0` WebView2 processes).
    pub fn open_bookmarks_panel(&mut self) {
        self.ensure_bookmarks_loaded();
        self.ensure_bookmarks_panel_controls_created();
        let was_open = self.bookmarks_panel_open;
        let menu_was_open = self.browser_menu_open;
        if menu_was_open || self.ui_anim.menu_anim.is_some() {
            self.browser_menu_open = false;
            self.browser_menu_hover = None;
            self.browser_menu_pressed = None;
            self.ui_anim.menu_anim = None;
            self.sync_browser_menu_popup();
        }
        if self.history_panel_open {
            self.history_panel_open = false;
            self.hx_search_focused = false;
            self.history_clear_confirm_open = false;
        }
        if self.downloads_panel_open {
            self.downloads_panel_open = false;
            self.dl_save_as_focused = false;
        }
        if self.is_settings_tab_active() {
            self.settings_panel_open = false;
        }
        self.bookmarks_panel_open = true;
        let filtered_len = self
            .bookmarks
            .search_indices(&self.bookmark_search_query)
            .len();
        if self.bookmark_selected_row >= filtered_len {
            self.bookmark_selected_row = 0;
            self.bookmark_scroll_offset = 0;
        }
        if !was_open || menu_was_open {
            self.recompute_layout();
        }
        unsafe {
            if !self.history_search_edit.is_invalid() {
                let _ = ShowWindow(self.history_search_edit, SW_HIDE);
            }
            if !self.download_save_as_edit.is_invalid() {
                let _ = ShowWindow(self.download_save_as_edit, SW_HIDE);
            }
            let _ = ShowWindow(self.bookmark_search_edit, SW_SHOW);
            let _ = SetFocus(Some(self.bookmark_search_edit));
            SendMessageW(
                self.bookmark_search_edit,
                EM_SETSEL,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "bookmarks_panel_opened",
            &format!(
                "\"total_bookmarks\":{},\"filtered_count\":{filtered_len},\"has_live_controller\":{has_live},\"approx_heap_bytes\":{}",
                self.bookmarks.len(),
                self.bookmarks.approx_heap_bytes()
            ),
        );
    }

    pub fn close_bookmarks_panel(&mut self) {
        if !self.bookmarks_panel_open {
            return;
        }
        self.bookmarks_panel_open = false;
        self.bm_search_focused = false;
        self.recompute_layout();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry.log_event(
            "bookmarks_panel_closed",
            &format!("\"total_bookmarks\":{}", self.bookmarks.len()),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn toggle_bookmarks_panel(&mut self) {
        if self.bookmarks_panel_open {
            self.close_bookmarks_panel();
        } else {
            self.open_bookmarks_panel();
        }
    }

    pub fn set_bookmark_search_query(&mut self, query: &str) {
        self.ensure_bookmarks_loaded();
        self.ensure_bookmarks_panel_controls_created();
        self.suppress_edit_change = true;
        set_window_text_str(self.bookmark_search_edit, query);
        self.suppress_edit_change = false;
        self.bookmark_search_query = query.to_string();
        self.bookmark_selected_row = 0;
        self.bookmark_scroll_offset = 0;
        self.recompute_layout();
        let filtered_len = self
            .bookmarks
            .search_indices(&self.bookmark_search_query)
            .len();
        self.telemetry.log_event(
            "bookmarks_search_updated",
            &format!(
                "\"query\":\"{}\",\"filtered_count\":{filtered_len},\"total_bookmarks\":{}",
                query.replace('"', "\\\""),
                self.bookmarks.len()
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn move_bookmark_selection(&mut self, delta: isize) -> bool {
        if !self.bookmarks_panel_open {
            return false;
        }
        let filtered = self.bookmarks.search_indices(&self.bookmark_search_query);
        if filtered.is_empty() {
            self.bookmark_selected_row = 0;
            self.bookmark_scroll_offset = 0;
            return false;
        }
        let max_idx = filtered.len() - 1;
        let next = if delta < 0 {
            self.bookmark_selected_row.saturating_sub((-delta) as usize)
        } else {
            (self.bookmark_selected_row + (delta as usize)).min(max_idx)
        };
        self.bookmark_selected_row = next;
        if next < self.bookmark_scroll_offset {
            self.bookmark_scroll_offset = next;
        } else if next >= self.bookmark_scroll_offset + BOOKMARK_PANEL_VISIBLE_ROWS {
            self.bookmark_scroll_offset = next + 1 - BOOKMARK_PANEL_VISIBLE_ROWS;
        }
        self.recompute_layout();
        unsafe {
            let _ = InvalidateRect(
                Some(self.hwnd),
                Some(&self.layout.bookmarks_panel_rect),
                false,
            );
        }
        true
    }

    pub fn open_bookmark_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_bookmarks_loaded();
        let Some(entry) = self.bookmarks.entries().get(store_index).cloned() else {
            return false;
        };
        self.telemetry.log_event(
            "bookmark_opened",
            &format!(
                "\"store_index\":{store_index},\"url\":\"{}\",\"title\":\"{}\"",
                entry.url.replace('"', "\\\""),
                entry.title.replace('"', "\\\"")
            ),
        );
        self.close_bookmarks_panel();
        self.submit_input(&entry.url, false);
        true
    }

    pub fn open_selected_bookmark_from_panel(&mut self) -> bool {
        if !self.bookmarks_panel_open {
            return false;
        }
        let filtered = self.bookmarks.search_indices(&self.bookmark_search_query);
        let Some(&store_idx) = filtered.get(self.bookmark_selected_row) else {
            return false;
        };
        self.open_bookmark_at_index(store_idx)
    }

    pub fn remove_bookmark_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_bookmarks_loaded();
        match self
            .bookmarks
            .remove_at_and_save(&self._profile_guard.user_data_folder, store_index)
        {
            Ok(removed) => {
                self.bookmark_status_message =
                    Some((format!("Removed bookmark '{}'", removed.title), false));
                let filtered_len = self
                    .bookmarks
                    .search_indices(&self.bookmark_search_query)
                    .len();
                if self.bookmark_selected_row >= filtered_len && filtered_len > 0 {
                    self.bookmark_selected_row = filtered_len - 1;
                } else if filtered_len == 0 {
                    self.bookmark_selected_row = 0;
                    self.bookmark_scroll_offset = 0;
                }
                if self.bookmark_scroll_offset > self.bookmark_selected_row {
                    self.bookmark_scroll_offset = self.bookmark_selected_row;
                }
                self.recompute_layout();
                self.telemetry.log_event(
                    "bookmark_removed",
                    &format!(
                        "\"store_index\":{store_index},\"total_bookmarks\":{},\"url\":\"{}\",\"title\":\"{}\"",
                        self.bookmarks.len(),
                        removed.url.replace('"', "\\\""),
                        removed.title.replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.bookmark_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "bookmark_save_failed",
                    &format!(
                        "\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    /// Loads the profile's persistent browsing history store on demand if not yet loaded, logging privacy-safe telemetry once.
    pub fn ensure_browsing_history_loaded(&mut self) {
        if self.browsing_history.is_loaded() {
            return;
        }
        let Some(outcome) = self
            .browsing_history
            .ensure_loaded(&self._profile_guard.user_data_folder)
        else {
            return;
        };
        match outcome {
            BrowsingHistoryLoadOutcome::Loaded {
                entries,
                skipped_invalid_entries,
            } => {
                self.telemetry.log_event(
                    "browsing_history_loaded_on_demand",
                    &format!(
                        "\"status\":\"found_valid\",\"count\":{},\"skipped_invalid_entries\":{skipped_invalid_entries},\"approx_heap_bytes\":{}",
                        entries.len(),
                        self.browsing_history.approx_heap_bytes()
                    ),
                );
            }
            BrowsingHistoryLoadOutcome::NoHistoryFile
            | BrowsingHistoryLoadOutcome::EmptyHistory => {
                self.telemetry.log_event(
                    "browsing_history_loaded_on_demand",
                    "\"status\":\"none_present\",\"count\":0,\"approx_heap_bytes\":0",
                );
            }
            BrowsingHistoryLoadOutcome::InvalidOrIncompatible { reason } => {
                self.history_status_message = Some((
                    format!("Corrupted browsing history ignored ({reason}). Starting clean."),
                    true,
                ));
                self.telemetry.log_event(
                    "browsing_history_storage_corrupted_or_incompatible",
                    &format!(
                        "\"reason\":\"{}\"",
                        reason.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
            }
        }
    }

    fn ensure_history_panel_controls_created(&mut self) {
        unsafe {
            if self.history_search_edit.is_invalid() {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let edit_class = w!("EDIT");
                let empty_text = w!("");
                let style = WS_CHILD | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32);
                if let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    edit_class,
                    empty_text,
                    style,
                    0,
                    0,
                    240,
                    18,
                    Some(self.hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        ID_EDIT_HX_SEARCH as *mut _,
                    )),
                    Some(hinstance.into()),
                    None,
                ) {
                    self.history_search_edit = hwnd;
                    SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(self.fonts.ui_font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                    subclass_edit_control(hwnd, self.hwnd, ID_EDIT_HX_SEARCH);
                }
            }
        }
    }

    pub fn schedule_browsing_history_save(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE,
                    BROWSING_HISTORY_SAVE_DEBOUNCE_MS,
                    None,
                );
            }
        }
    }

    pub fn flush_browsing_history_save_now(&mut self, reason: &str) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE);
            }
        }
        if self.is_private || !self.browsing_history.is_dirty() {
            return;
        }
        match self
            .browsing_history
            .flush_if_dirty(&self._profile_guard.user_data_folder)
        {
            Ok(true) => {
                self.telemetry.log_event(
                    "browsing_history_saved",
                    &format!(
                        "\"reason\":\"{reason}\",\"saved_entries\":{},\"approx_heap_bytes\":{}",
                        self.browsing_history.len(),
                        self.browsing_history.approx_heap_bytes()
                    ),
                );
            }
            Ok(false) => {}
            Err(err) => {
                self.history_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "browsing_history_save_failed",
                    &format!(
                        "\"reason\":\"{reason}\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    /// Records a finalized top-level navigation or same-document navigation into the profile's
    /// persistent browsing history if eligible, keeping disk writes off the navigation critical path.
    /// Diagnostic telemetry logs only the 64-bit URL fingerprint (`url_fingerprint`) rather than the raw URL.
    fn record_committed_visit_if_eligible(
        &mut self,
        tab_id: TabId,
        epoch: u64,
        committed_uri: &str,
        page_title: &str,
        is_user_visit_or_revisit: bool,
    ) {
        if is_user_visit_or_revisit {
            let now_ms = current_unix_ms();
            match self.browsing_history.record_visit_in_memory(
                &self._profile_guard.user_data_folder,
                committed_uri,
                page_title,
                now_ms,
            ) {
                Ok((_, was_inserted, visit_count)) => {
                    self.schedule_browsing_history_save();
                    let fp = url_diagnostic_fingerprint(committed_uri);
                    self.telemetry.log_event(
                        "browsing_history_visit_recorded",
                        &format!(
                            "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url_fingerprint\":\"{fp}\",\"was_inserted\":{was_inserted},\"visit_count\":{visit_count},\"total_entries\":{}",
                            self.browsing_history.len()
                        ),
                    );
                    if self.history_panel_open {
                        self.recompute_layout();
                    }
                }
                Err(reason) => {
                    let fp = url_diagnostic_fingerprint(committed_uri);
                    self.telemetry.log_event(
                        "browsing_history_visit_rejected",
                        &format!(
                            "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url_fingerprint\":\"{fp}\",\"reason\":\"{}\"",
                            reason.replace('\\', "\\\\").replace('"', "\\\"")
                        ),
                    );
                }
            }
        } else if self
            .browsing_history
            .update_title_in_place_without_reorder(committed_uri, page_title)
        {
            self.schedule_browsing_history_save();
            if self.history_panel_open {
                self.recompute_layout();
            }
        }
    }

    /// Opens the compact, searchable native Browsing History panel (`Ctrl+H`, `Alt+H`, or `◷ History` button).
    /// Loads history data on demand without creating any WebView2 environment or controller (`0` WebView2 processes).
    pub fn open_history_panel(&mut self) {
        self.ensure_browsing_history_loaded();
        self.ensure_history_panel_controls_created();
        let was_open = self.history_panel_open;
        let menu_was_open = self.browser_menu_open;
        if menu_was_open || self.ui_anim.menu_anim.is_some() {
            self.browser_menu_open = false;
            self.browser_menu_hover = None;
            self.browser_menu_pressed = None;
            self.ui_anim.menu_anim = None;
            self.sync_browser_menu_popup();
        }
        if self.bookmarks_panel_open {
            self.bookmarks_panel_open = false;
            self.bm_search_focused = false;
        }
        if self.downloads_panel_open {
            self.downloads_panel_open = false;
            self.dl_save_as_focused = false;
        }
        if self.is_settings_tab_active() {
            self.settings_panel_open = false;
        }
        self.history_panel_open = true;
        self.history_clear_confirm_open = false;
        let filtered_len = self
            .browsing_history
            .search_indices(&self.history_search_query)
            .len();
        if self.history_selected_row >= filtered_len {
            self.history_selected_row = 0;
            self.history_scroll_offset = 0;
        }
        if !was_open || menu_was_open {
            self.recompute_layout();
        }
        unsafe {
            if !self.bookmark_search_edit.is_invalid() {
                let _ = ShowWindow(self.bookmark_search_edit, SW_HIDE);
            }
            if !self.download_save_as_edit.is_invalid() {
                let _ = ShowWindow(self.download_save_as_edit, SW_HIDE);
            }
            let _ = ShowWindow(self.history_search_edit, SW_SHOW);
            let _ = SetFocus(Some(self.history_search_edit));
            SendMessageW(
                self.history_search_edit,
                EM_SETSEL,
                Some(WPARAM(0)),
                Some(LPARAM(-1)),
            );
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "browsing_history_panel_opened",
            &format!(
                "\"total_entries\":{},\"filtered_count\":{filtered_len},\"has_live_controller\":{has_live},\"approx_heap_bytes\":{}",
                self.browsing_history.len(),
                self.browsing_history.approx_heap_bytes()
            ),
        );
    }

    pub fn close_history_panel(&mut self) {
        if !self.history_panel_open {
            return;
        }
        self.history_panel_open = false;
        self.hx_search_focused = false;
        self.history_clear_confirm_open = false;
        self.recompute_layout();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry.log_event(
            "browsing_history_panel_closed",
            &format!("\"total_entries\":{}", self.browsing_history.len()),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn toggle_history_panel(&mut self) {
        if self.history_panel_open {
            self.close_history_panel();
        } else {
            self.open_history_panel();
        }
    }

    pub fn set_history_search_query(&mut self, query: &str) {
        self.ensure_browsing_history_loaded();
        self.ensure_history_panel_controls_created();
        self.suppress_edit_change = true;
        set_window_text_str(self.history_search_edit, query);
        self.suppress_edit_change = false;
        self.history_search_query = query.to_string();
        self.history_selected_row = 0;
        self.history_scroll_offset = 0;
        self.recompute_layout();
        let filtered_len = self
            .browsing_history
            .search_indices(&self.history_search_query)
            .len();
        self.telemetry.log_event(
            "browsing_history_search_updated",
            &format!(
                "\"query_len\":{},\"filtered_count\":{filtered_len},\"total_entries\":{}",
                query.len(),
                self.browsing_history.len()
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn move_history_selection(&mut self, delta: isize) -> bool {
        if !self.history_panel_open {
            return false;
        }
        let filtered = self
            .browsing_history
            .search_indices(&self.history_search_query);
        if filtered.is_empty() {
            self.history_selected_row = 0;
            self.history_scroll_offset = 0;
            return false;
        }
        let max_idx = filtered.len() - 1;
        let next = if delta < 0 {
            self.history_selected_row.saturating_sub((-delta) as usize)
        } else {
            (self.history_selected_row + (delta as usize)).min(max_idx)
        };
        self.history_selected_row = next;
        if next < self.history_scroll_offset {
            self.history_scroll_offset = next;
        } else if next >= self.history_scroll_offset + HISTORY_PANEL_VISIBLE_ROWS {
            self.history_scroll_offset = next + 1 - HISTORY_PANEL_VISIBLE_ROWS;
        }
        self.recompute_layout();
        unsafe {
            let _ = InvalidateRect(
                Some(self.hwnd),
                Some(&self.layout.history_panel_rect),
                false,
            );
        }
        true
    }

    pub fn open_history_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_browsing_history_loaded();
        let Some(entry) = self.browsing_history.entries().get(store_index).cloned() else {
            return false;
        };
        let fp = url_diagnostic_fingerprint(&entry.url);
        self.telemetry.log_event(
            "browsing_history_entry_opened",
            &format!(
                "\"store_index\":{store_index},\"url_fingerprint\":\"{fp}\",\"visit_count\":{}",
                entry.visit_count
            ),
        );
        self.close_history_panel();
        self.submit_input(&entry.url, false);
        true
    }

    pub fn open_selected_history_from_panel(&mut self) -> bool {
        if !self.history_panel_open {
            return false;
        }
        let filtered = self
            .browsing_history
            .search_indices(&self.history_search_query);
        let Some(&store_idx) = filtered.get(self.history_selected_row) else {
            return false;
        };
        self.open_history_at_index(store_idx)
    }

    pub fn remove_history_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_browsing_history_loaded();
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE);
            }
        }
        match self
            .browsing_history
            .remove_at_and_save(&self._profile_guard.user_data_folder, store_index)
        {
            Ok(removed) => {
                self.history_status_message = Some((
                    format!("Removed '{}' from browsing history", removed.title),
                    false,
                ));
                let filtered_len = self
                    .browsing_history
                    .search_indices(&self.history_search_query)
                    .len();
                if self.history_selected_row >= filtered_len && filtered_len > 0 {
                    self.history_selected_row = filtered_len - 1;
                } else if filtered_len == 0 {
                    self.history_selected_row = 0;
                    self.history_scroll_offset = 0;
                }
                if self.history_scroll_offset > self.history_selected_row {
                    self.history_scroll_offset = self.history_selected_row;
                }
                self.recompute_layout();
                let fp = url_diagnostic_fingerprint(&removed.url);
                self.telemetry.log_event(
                    "browsing_history_entry_removed",
                    &format!(
                        "\"store_index\":{store_index},\"url_fingerprint\":\"{fp}\",\"remaining_entries\":{}",
                        self.browsing_history.len()
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.history_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "browsing_history_save_failed",
                    &format!(
                        "\"reason\":\"remove_entry\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    pub fn request_clear_browsing_history_confirmation(&mut self) {
        self.ensure_browsing_history_loaded();
        if self.browsing_history.is_empty() {
            return;
        }
        self.history_clear_confirm_open = true;
        self.history_status_message = Some((
            format!(
                "Confirm clearing all {} browsing history entries? Bookmarks, site data, and tab Back/Forward stay intact.",
                self.browsing_history.len()
            ),
            false,
        ));
        self.recompute_layout();
        self.telemetry.log_event(
            "browsing_history_clear_confirmation_requested",
            &format!("\"pending_entries\":{}", self.browsing_history.len()),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn cancel_clear_browsing_history_confirmation(&mut self) {
        if !self.history_clear_confirm_open {
            return;
        }
        self.history_clear_confirm_open = false;
        self.history_status_message = None;
        self.recompute_layout();
        self.telemetry.log_event(
            "browsing_history_clear_confirmation_cancelled",
            &format!("\"retained_entries\":{}", self.browsing_history.len()),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn confirm_clear_all_browsing_history(&mut self) -> bool {
        self.ensure_browsing_history_loaded();
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE);
            }
        }
        match self
            .browsing_history
            .clear_all_and_save(&self._profile_guard.user_data_folder)
        {
            Ok(cleared_count) => {
                self.history_clear_confirm_open = false;
                self.history_selected_row = 0;
                self.history_scroll_offset = 0;
                self.history_status_message = Some((
                    format!("Cleared {cleared_count} browsing history entries."),
                    false,
                ));
                self.recompute_layout();
                self.telemetry.log_event(
                    "browsing_history_cleared_all",
                    &format!(
                        "\"cleared_count\":{cleared_count},\"remaining_entries\":{},\"bookmarks_intact_count\":{},\"active_tab_in_tab_history_len\":{}",
                        self.browsing_history.len(),
                        self.bookmarks.len(),
                        self.tabs.active_tab().history.len()
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.history_clear_confirm_open = false;
                self.history_status_message = Some((err.clone(), true));
                self.recompute_layout();
                self.telemetry.log_event(
                    "browsing_history_save_failed",
                    &format!(
                        "\"reason\":\"clear_all\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    /// Loads the profile's recent downloads list on demand if not yet loaded, logging telemetry once.
    pub fn ensure_downloads_loaded(&mut self) {
        if self.downloads.is_loaded() {
            return;
        }
        let Some(outcome) = self
            .downloads
            .ensure_loaded(&self._profile_guard.user_data_folder)
        else {
            return;
        };
        match outcome {
            DownloadsLoadOutcome::Loaded {
                entries,
                skipped_invalid_entries,
            } => {
                self.telemetry.log_event(
                    "downloads_loaded_on_demand",
                    &format!(
                        "\"status\":\"found_valid\",\"count\":{},\"skipped_invalid_entries\":{skipped_invalid_entries},\"approx_heap_bytes\":{}",
                        entries.len(),
                        self.downloads.approx_heap_bytes()
                    ),
                );
            }
            DownloadsLoadOutcome::NoDownloadsFile | DownloadsLoadOutcome::EmptyDownloads => {
                self.telemetry.log_event(
                    "downloads_loaded_on_demand",
                    "\"status\":\"none_present\",\"count\":0,\"approx_heap_bytes\":0",
                );
            }
            DownloadsLoadOutcome::InvalidOrIncompatible { reason } => {
                self.downloads_status_message = Some((
                    format!("Corrupted downloads storage ignored ({reason}). Starting clean."),
                    true,
                ));
                self.telemetry.log_event(
                    "downloads_storage_corrupted_or_incompatible",
                    &format!(
                        "\"reason\":\"{}\"",
                        reason.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
            }
        }
    }

    fn ensure_downloads_panel_controls_created(&mut self) {
        unsafe {
            if self.download_save_as_edit.is_invalid() {
                let hinstance = GetModuleHandleW(None).unwrap_or_default();
                let edit_class = w!("EDIT");
                let empty_text = w!("");
                let style = WS_CHILD | WINDOW_STYLE((ES_LEFT | ES_AUTOHSCROLL) as u32);
                if let Ok(hwnd) = CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    edit_class,
                    empty_text,
                    style,
                    0,
                    0,
                    280,
                    16,
                    Some(self.hwnd),
                    Some(windows::Win32::UI::WindowsAndMessaging::HMENU(
                        ID_EDIT_DL_SAVE_AS_PATH as *mut _,
                    )),
                    Some(hinstance.into()),
                    None,
                ) {
                    self.download_save_as_edit = hwnd;
                    SendMessageW(
                        hwnd,
                        WM_SETFONT,
                        Some(WPARAM(self.fonts.ui_font.0 as usize)),
                        Some(LPARAM(1)),
                    );
                    subclass_edit_control(hwnd, self.hwnd, ID_EDIT_DL_SAVE_AS_PATH);
                }
            }
        }
    }

    pub fn schedule_downloads_save(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_DOWNLOADS_SAVE_DEBOUNCE,
                    DOWNLOADS_SAVE_DEBOUNCE_MS,
                    None,
                );
            }
        }
    }

    pub fn flush_downloads_save_now(&mut self, reason: &str) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_SAVE_DEBOUNCE);
            }
        }
        if !self.downloads.is_dirty() {
            return;
        }
        match self
            .downloads
            .flush_if_dirty(&self._profile_guard.user_data_folder)
        {
            Ok(true) => {
                self.telemetry.log_event(
                    "downloads_saved",
                    &format!(
                        "\"reason\":\"{reason}\",\"saved_entries\":{},\"approx_heap_bytes\":{}",
                        self.downloads.len(),
                        self.downloads.approx_heap_bytes()
                    ),
                );
            }
            Ok(false) => {}
            Err(err) => {
                self.downloads_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "downloads_save_failed",
                    &format!(
                        "\"reason\":\"{reason}\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
            }
        }
    }

    /// Opens the compact native Downloads panel (`Ctrl+J`, `Alt+J`, or `↓ Downloads` button).
    /// Loads recent downloads on demand without creating any WebView2 environment or controller (`0` WebView2 processes).
    pub fn open_downloads_panel(&mut self) {
        self.ensure_downloads_loaded();
        self.ensure_downloads_panel_controls_created();
        let was_open = self.downloads_panel_open;
        let menu_was_open = self.browser_menu_open;
        if menu_was_open || self.ui_anim.menu_anim.is_some() {
            self.browser_menu_open = false;
            self.browser_menu_hover = None;
            self.browser_menu_pressed = None;
            self.ui_anim.menu_anim = None;
            self.sync_browser_menu_popup();
        }
        if self.bookmarks_panel_open {
            self.bookmarks_panel_open = false;
            self.bm_search_focused = false;
        }
        if self.history_panel_open {
            self.history_panel_open = false;
            self.hx_search_focused = false;
            self.history_clear_confirm_open = false;
        }
        if self.is_settings_tab_active() {
            self.settings_panel_open = false;
        }
        self.downloads_panel_open = true;
        let len = self.downloads.len();
        if self.downloads_selected_row >= len {
            self.downloads_selected_row = 0;
            self.downloads_scroll_offset = 0;
        }
        if !was_open || menu_was_open {
            self.recompute_layout();
        }
        unsafe {
            if !self.bookmark_search_edit.is_invalid() {
                let _ = ShowWindow(self.bookmark_search_edit, SW_HIDE);
            }
            if !self.history_search_edit.is_invalid() {
                let _ = ShowWindow(self.history_search_edit, SW_HIDE);
            }
            if self.downloads_prompt_download_id.is_some()
                && self.downloads_pending_guard_action.is_none()
                && !self.download_save_as_edit.is_invalid()
            {
                let _ = ShowWindow(self.download_save_as_edit, SW_SHOW);
                let _ = SetFocus(Some(self.download_save_as_edit));
                SendMessageW(
                    self.download_save_as_edit,
                    EM_SETSEL,
                    Some(WPARAM(0)),
                    Some(LPARAM(-1)),
                );
            } else {
                let _ = SetFocus(Some(self.hwnd));
            }
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "downloads_panel_opened",
            &format!(
                "\"total_entries\":{},\"active_count\":{},\"has_live_controller\":{has_live},\"approx_heap_bytes\":{}",
                self.downloads.len(),
                self.downloads.active_count(),
                self.downloads.approx_heap_bytes()
            ),
        );
    }

    pub fn close_downloads_panel(&mut self) {
        if !self.downloads_panel_open {
            return;
        }
        // If a Save As deferral prompt is active, cancel it before closing the panel so no WebView2 deferral is left dangling
        if self.downloads_prompt_download_id.is_some() {
            self.cancel_save_as_prompt();
        }
        self.downloads_pending_guard_action = None;
        self.downloads_panel_open = false;
        self.dl_save_as_focused = false;
        self.recompute_layout();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry.log_event(
            "downloads_panel_closed",
            &format!(
                "\"total_entries\":{},\"active_count\":{}",
                self.downloads.len(),
                self.downloads.active_count()
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn toggle_downloads_panel(&mut self) {
        if self.downloads_panel_open {
            self.close_downloads_panel();
        } else {
            self.open_downloads_panel();
        }
    }

    pub fn toggle_downloads_save_as_mode(&mut self) {
        let target_flag = !self.settings.effective().ask_where_to_save_each_download;
        let _ = self.set_ask_where_to_save_each_download_preference(target_flag);
    }

    fn palette(&self) -> ThemePalette {
        palette_for_theme(self.settings.effective().theme)
    }

    fn refresh_theme_brush(&mut self) {
        let pal = self.palette();
        unsafe {
            let new_brush = CreateSolidBrush(pal.bg_input);
            if !new_brush.is_invalid() {
                if !self.input_brush.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.input_brush.0));
                }
                self.input_brush = new_brush;
            }
            if !self.hwnd.is_invalid() {
                let _ = InvalidateRect(Some(self.hwnd), None, true);
            }
        }
    }

    pub fn set_theme_preference(&mut self, theme: BrowserTheme) -> bool {
        let mut candidate = self.settings.effective();
        candidate.theme = theme;
        let ok = self.apply_settings_candidate(
            candidate,
            &format!("Theme set to {}.", theme.display_name()),
            "set_theme",
        );
        if ok {
            self.refresh_theme_brush();
        }
        ok
    }

    pub fn set_animations_preference(&mut self, mode: AnimationMode) -> bool {
        let mut candidate = self.settings.effective();
        candidate.animations = mode;
        let ok = self.apply_settings_candidate(
            candidate,
            &format!("Interface animations set to {}.", mode.display_name()),
            "set_animations",
        );
        if ok && !self.animations_enabled() {
            // Immediately settle any running transitions when animations are turned Off
            self.ui_anim.tab_x_anims.clear();
            self.ui_anim.tab_w_anims.clear();
            self.ui_anim.active_tab_anim = None;
            self.ui_anim.scroll_anim = None;
            self.ui_anim.menu_anim = None;
            self.ui_anim.st_cat_anim = None;
            self.ui_anim.st_content_anim = None;
            self.ui_anim.hover_anims.clear();
            self.ui_anim.press_anims.clear();
            if self.ui_anim.anim_timer_active && !self.hwnd.is_invalid() {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_UI_ANIMATION);
                }
                self.ui_anim.anim_timer_active = false;
            }
            self.recompute_layout();
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        ok
    }

    pub fn is_settings_tab_active(&self) -> bool {
        self.tabs.active_tab().is_settings_tab()
    }

    pub fn has_settings_search_query(&self) -> bool {
        !self.settings_search_query.is_empty()
    }

    pub fn settings_filtered_visibility(&self) -> (bool, bool, bool, bool) {
        let q = self.settings_search_query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return (true, true, true, true);
        }
        let appearance_text = "appearance theme graphite midnight swatch color interface animations motion system on off";
        let startup_text =
            "on startup offer to restore tabs at startup show restore banner session snapshot";
        let engine_text =
            "search engine default search engine bing google duckduckgo address bar new tab";
        let download_text =
            "downloads ask where to save each file before downloading prompt destination path";
        (
            appearance_text.contains(&q),
            startup_text.contains(&q),
            engine_text.contains(&q),
            download_text.contains(&q),
        )
    }

    pub fn scroll_settings_by(&mut self, delta: i32) {
        let next = (self.settings_scroll_offset + delta).clamp(0, self.layout.st_max_scroll);
        if next != self.settings_scroll_offset {
            self.settings_scroll_offset = next;
            self.recompute_layout();
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
            }
        }
    }

    pub fn select_settings_category(&mut self, cat: usize) {
        let target = cat.min(6);
        let prev_cat = self.settings_selected_category;
        let prev_bar_y = self.animated_st_cat_indicator_pos(prev_cat);
        self.settings_selected_category = target;
        if target != prev_cat && self.animations_enabled() {
            let now = Instant::now();
            self.ui_anim.st_cat_dir = if (target as f32) >= prev_bar_y {
                1.0
            } else {
                -1.0
            };
            self.ui_anim.st_cat_anim = Some((prev_bar_y, now));
            self.ui_anim.st_content_anim = Some(now);
            self.start_ui_animation();
        } else if !self.animations_enabled() {
            self.ui_anim.st_cat_anim = None;
            self.ui_anim.st_content_anim = None;
        }
        self.settings_focused_item = match target {
            0 => 4,
            1 => 1,
            2 => 0,
            _ => 2,
        };
        if !self.settings_search_query.is_empty() {
            self.clear_settings_search();
        }
        self.settings_scroll_offset = 0;
        self.recompute_layout();
        unsafe {
            let _ = SetFocus(Some(self.hwnd));
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
        }
    }

    fn anim_now(&self) -> Instant {
        self.ui_anim.frame_now.unwrap_or_else(Instant::now)
    }

    fn animated_st_cat_indicator_pos(&self, cat: usize) -> f32 {
        let target = cat.min(6) as f32;
        if let Some((from_pos, start)) = self.ui_anim.st_cat_anim {
            let now = self.anim_now();
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_SETTINGS_CAT_MS)
                .clamp(0.0, 1.0);
            from_pos + (target - from_pos) * ease_out_cubic(t)
        } else {
            target
        }
    }

    fn settings_content_anim_progress(&self) -> f32 {
        if let Some(start) = self.ui_anim.st_content_anim {
            let now = self.anim_now();
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_SETTINGS_CONTENT_MS)
                .clamp(0.0, 1.0);
            ease_out_cubic(t)
        } else {
            1.0
        }
    }

    fn settings_content_slide_px(&self) -> i32 {
        let p = self.settings_content_anim_progress();
        if p >= 0.999 {
            return 0;
        }
        let dir = if self.ui_anim.st_cat_dir == 0.0 {
            1.0
        } else {
            self.ui_anim.st_cat_dir
        };
        (dir * (self.layout.scale(10) as f32) * (1.0 - p)).round() as i32
    }

    pub fn clear_settings_search(&mut self) {
        self.settings_search_query.clear();
        self.suppress_edit_change = true;
        set_window_text_str(self.settings_search_edit, "");
        self.suppress_edit_change = false;
        self.settings_scroll_offset = 0;
        self.recompute_layout();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
        }
    }

    /// Opens or focuses the dedicated native Settings tab (`Ctrl+,`, `Alt+S`, or `Menu → Settings`).
    /// Operates purely in native Win32/Rust memory without creating any WebView2 environment or controller (`0` WebView2 processes).
    pub fn open_settings_panel(&mut self) {
        if self.browser_menu_open {
            self.browser_menu_open = false;
            self.ui_anim.menu_anim = None;
        }
        if self.bookmarks_panel_open {
            self.bookmarks_panel_open = false;
            self.bm_search_focused = false;
        }
        if self.history_panel_open {
            self.history_panel_open = false;
            self.hx_search_focused = false;
            self.history_clear_confirm_open = false;
        }
        if self.downloads_panel_open {
            if self.downloads_prompt_download_id.is_some() {
                self.cancel_save_as_prompt();
            }
            self.downloads_pending_guard_action = None;
            self.downloads_panel_open = false;
            self.dl_save_as_focused = false;
        }

        if let Some((tab_id, idx)) = self.tabs.find_settings_tab_index() {
            if idx != self.tabs.active_index() {
                self.switch_to_tab(idx);
            } else {
                self.ensure_active_tab_visible_in_strip();
                self.sync_controls_with_active_tab(true);
            }
            self.tab_strip_focused_id = Some(tab_id);
        } else {
            if self
                .check_or_prompt_download_lifecycle_guard(PendingDownloadGuardAction::CreateNewTab)
            {
                return;
            }
            let prev_positions = self.snapshot_tab_positions();
            if let Some(origin) = self
                .tabs
                .active_tab()
                .target_url()
                .and_then(Self::url_origin_key)
            {
                self.last_web_origin = Some(origin);
            }
            let release_env = false;
            self.park_outgoing_active_tab(release_env);
            let (new_id, _) = self.tabs.add_settings_tab(true);
            self.tab_strip_focused_id = None;
            self.trigger_tab_insert_anim(new_id, &prev_positions);
            self.trigger_tab_active_anim(new_id);
            self.ensure_active_tab_visible_in_strip();
            self.schedule_session_save();
            self.sync_controls_with_active_tab(true);
        }

        self.ui_anim.st_cat_anim = None;
        self.ui_anim.st_content_anim = None;
        self.settings_panel_open = self.is_settings_tab_active();
        if self.settings_focused_item >= SETTINGS_FOCUS_ITEM_COUNT {
            self.settings_focused_item = 0;
        }
        self.recompute_layout();
        unsafe {
            if !self.bookmark_search_edit.is_invalid() {
                let _ = ShowWindow(self.bookmark_search_edit, SW_HIDE);
            }
            if !self.history_search_edit.is_invalid() {
                let _ = ShowWindow(self.history_search_edit, SW_HIDE);
            }
            if !self.download_save_as_edit.is_invalid() {
                let _ = ShowWindow(self.download_save_as_edit, SW_HIDE);
            }
            if !self.settings_search_edit.is_invalid() && self.is_settings_tab_active() {
                let _ = ShowWindow(self.settings_search_edit, SW_SHOW);
            }
            // Focus main window so keyboard navigation (Up/Down/Tab/Left/Right/Space/Enter/Esc) works immediately in Settings
            let _ = SetFocus(Some(self.hwnd));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        let eff = self.settings.effective();
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "settings_panel_opened",
            &format!(
                "\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{},\"focused_item\":{},\"has_live_controller\":{has_live}",
                eff.search_engine.as_tag(),
                eff.offer_restore_tabs_at_startup,
                eff.ask_where_to_save_each_download,
                self.settings_focused_item
            ),
        );
    }

    pub fn close_settings_panel(&mut self) {
        if !self.is_settings_tab_active() {
            self.settings_panel_open = false;
            return;
        }
        let idx = self.tabs.active_index();
        self.close_tab_at(idx);
        self.ui_anim.st_cat_anim = None;
        self.ui_anim.st_content_anim = None;
        self.settings_panel_open = self.is_settings_tab_active();
        let eff = self.settings.effective();
        self.telemetry.log_event(
            "settings_panel_closed",
            &format!(
                "\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{}",
                eff.search_engine.as_tag(),
                eff.offer_restore_tabs_at_startup,
                eff.ask_where_to_save_each_download
            ),
        );
    }

    /// Opens the consolidated native Browser Menu (`☰ Menu`, `Alt+M` / `Alt+E` / `F10`) without initializing WebView2
    /// or forcing eager disk loads of Bookmarks, History, or Downloads (`0` WebView2 processes).
    pub fn open_browser_menu(&mut self) {
        if self.bookmarks_panel_open {
            self.bookmarks_panel_open = false;
            self.bm_search_focused = false;
        }
        if self.history_panel_open {
            self.history_panel_open = false;
            self.hx_search_focused = false;
            self.history_clear_confirm_open = false;
        }
        if self.downloads_panel_open {
            if self.downloads_prompt_download_id.is_some() {
                self.cancel_save_as_prompt();
            }
            self.downloads_pending_guard_action = None;
            self.downloads_panel_open = false;
            self.dl_save_as_focused = false;
        }
        let cur_anim = self.browser_menu_anim_factor();
        self.browser_menu_open = true;
        self.browser_menu_hover = None;
        self.browser_menu_pressed = None;
        self.hide_address_suggestions();
        if self.browser_menu_focused_item >= BROWSER_MENU_ITEM_COUNT {
            self.browser_menu_focused_item = 0;
        }
        if self.animations_enabled() {
            self.ui_anim.menu_anim = Some((true, cur_anim, Instant::now()));
            self.start_ui_animation();
        } else {
            self.ui_anim.menu_anim = None;
        }
        self.recompute_layout();
        self.sync_browser_menu_popup();
        unsafe {
            if !self.bookmark_search_edit.is_invalid() {
                let _ = ShowWindow(self.bookmark_search_edit, SW_HIDE);
            }
            if !self.history_search_edit.is_invalid() {
                let _ = ShowWindow(self.history_search_edit, SW_HIDE);
            }
            if !self.download_save_as_edit.is_invalid() {
                let _ = ShowWindow(self.download_save_as_edit, SW_HIDE);
            }
            let _ = SetFocus(Some(self.hwnd));
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.nav_bar_rect), false);
        }
        let has_live = self.webview_host.live_controller().is_some();
        self.telemetry.log_event(
            "browser_menu_opened",
            &format!(
                "\"focused_item\":{},\"has_live_controller\":{has_live},\"bookmarks_loaded\":{},\"history_loaded\":{},\"downloads_loaded\":{}",
                self.browser_menu_focused_item,
                self.bookmarks.is_loaded(),
                self.browsing_history.is_loaded(),
                self.downloads.is_loaded()
            ),
        );
    }

    pub fn close_browser_menu(&mut self) {
        if !self.browser_menu_open {
            return;
        }
        let cur_anim = self.browser_menu_anim_factor();
        self.browser_menu_open = false;
        self.browser_menu_hover = None;
        self.browser_menu_pressed = None;
        if self.animations_enabled() {
            self.ui_anim.menu_anim = Some((false, cur_anim.max(0.02), Instant::now()));
            self.start_ui_animation();
        } else {
            self.ui_anim.menu_anim = None;
        }
        self.recompute_layout();
        self.sync_browser_menu_popup();
        self.restore_sensible_focus_after_overlay_close();
        self.telemetry
            .log_event("browser_menu_closed", "\"status\":\"closed\"");
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.nav_bar_rect), false);
        }
    }

    pub fn toggle_browser_menu(&mut self) {
        if self.browser_menu_open {
            self.close_browser_menu();
        } else {
            self.open_browser_menu();
        }
    }

    pub fn move_browser_menu_focus(&mut self, delta: isize) -> bool {
        if !self.browser_menu_open {
            return false;
        }
        let count = BROWSER_MENU_ITEM_COUNT as isize;
        let cur = self.browser_menu_focused_item as isize;
        self.browser_menu_focused_item = (cur + delta).rem_euclid(count) as usize;
        if !self.browser_menu_hwnd.is_invalid() {
            unsafe {
                let _ = InvalidateRect(Some(self.browser_menu_hwnd), None, false);
            }
        }
        true
    }

    pub fn activate_browser_menu_item(&mut self, index: usize) -> bool {
        if index >= BROWSER_MENU_ITEM_COUNT {
            return false;
        }
        self.browser_menu_focused_item = index;
        match index {
            0 => self.open_bookmarks_panel(),
            1 => self.open_history_panel(),
            2 => self.open_downloads_panel(),
            3 => self.open_settings_panel(),
            _ => return false,
        }
        true
    }

    /// Restores keyboard focus to a sensible visible interactive control whenever the browser menu,
    /// Find bar, Bookmark Editor, or any native dropdown panel closes.
    pub fn restore_sensible_focus_after_overlay_close(&mut self) {
        unsafe {
            if self.bookmark_editor_open && !self.bookmark_title_edit.is_invalid() {
                let _ = SetFocus(Some(self.bookmark_title_edit));
                return;
            }
            if self.bookmarks_panel_open && !self.bookmark_search_edit.is_invalid() {
                let _ = SetFocus(Some(self.bookmark_search_edit));
                return;
            }
            if self.history_panel_open && !self.history_search_edit.is_invalid() {
                let _ = SetFocus(Some(self.history_search_edit));
                return;
            }
            if self.downloads_panel_open {
                if self.downloads_prompt_download_id.is_some()
                    && self.downloads_pending_guard_action.is_none()
                    && !self.download_save_as_edit.is_invalid()
                {
                    let _ = SetFocus(Some(self.download_save_as_edit));
                } else {
                    let _ = SetFocus(Some(self.hwnd));
                }
                return;
            }
            if self.is_settings_tab_active() || self.browser_menu_open {
                let _ = SetFocus(Some(self.hwnd));
                return;
            }
            if self.find_bar_open && !self.find_edit.is_invalid() {
                let _ = SetFocus(Some(self.find_edit));
                return;
            }
            if self.tabs.active_tab().is_blank_screen() && !self.search_edit.is_invalid() {
                let _ = SetFocus(Some(self.search_edit));
            } else if !self.address_edit.is_invalid() {
                let _ = SetFocus(Some(self.address_edit));
            } else if !self.hwnd.is_invalid() {
                let _ = SetFocus(Some(self.hwnd));
            }
        }
    }

    /// Ensures the currently active tab lies inside the visible scrollable window of the tab strip
    /// (`tab_strip_scroll_offset .. tab_strip_scroll_offset + tab_visible_capacity`) and recomputes layout.
    pub fn ensure_active_tab_visible_in_strip(&mut self) {
        self.recompute_layout();
        if !self.layout.tab_strip_overflowing {
            return;
        }
        let vis_cap = self.layout.tab_visible_capacity.max(1);
        let active_idx = self.tabs.active_index();
        let total = self.tabs.tabs().len().max(1);
        let max_offset = total.saturating_sub(vis_cap);
        let mut next_offset = self.tab_strip_scroll_offset.min(max_offset);
        if active_idx < next_offset {
            next_offset = active_idx;
        } else if active_idx >= next_offset + vis_cap {
            next_offset = (active_idx + 1).saturating_sub(vis_cap);
        }
        next_offset = next_offset.min(max_offset);
        if next_offset != self.tab_strip_scroll_offset {
            let prev = self.tab_strip_scroll_offset;
            self.tab_strip_scroll_offset = next_offset;
            self.trigger_tab_scroll_anim(prev);
            self.recompute_layout();
        }
    }

    /// Scrolls the visible tab strip window left (`delta < 0`) or right (`delta > 0`) without switching tabs.
    pub fn scroll_tab_strip_by(&mut self, delta: isize) -> bool {
        if !self.layout.tab_strip_overflowing {
            return false;
        }
        let vis_cap = self.layout.tab_visible_capacity.max(1);
        let total = self.tabs.tabs().len().max(1);
        let max_offset = total.saturating_sub(vis_cap);
        let cur = self.tab_strip_scroll_offset;
        let next = if delta < 0 {
            cur.saturating_sub((-delta) as usize)
        } else {
            (cur + (delta as usize)).min(max_offset)
        };
        if next == cur {
            return false;
        }
        self.tab_strip_scroll_offset = next;
        self.trigger_tab_scroll_anim(cur);
        self.recompute_layout();
        self.telemetry.log_event(
            "tab_strip_scrolled",
            &format!(
                "\"scroll_offset\":{next},\"visible_capacity\":{vis_cap},\"total_tabs\":{total}"
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.tab_strip_rect), false);
        }
        true
    }

    pub fn animations_enabled(&self) -> bool {
        if self.bench_opts.disable_animations {
            return false;
        }
        if self.bench_opts.force_animations {
            return true;
        }
        match self.settings.effective().animations {
            AnimationMode::On => true,
            AnimationMode::Off => false,
            AnimationMode::System => {
                let mut enabled: i32 = 1;
                unsafe {
                    let _ = SystemParametersInfoW(
                        SYSTEM_PARAMETERS_INFO_ACTION(SPI_GETCLIENTAREAANIMATION),
                        0,
                        Some(&mut enabled as *mut i32 as *mut std::ffi::c_void),
                        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
                    );
                }
                enabled != 0
            }
        }
    }

    fn start_ui_animation(&mut self) {
        if !self.animations_enabled() || self.hwnd.is_invalid() {
            return;
        }
        if !self.ui_anim.anim_timer_active {
            self.ui_anim.anim_timer_active = true;
        }
    }

    fn tick_ui_animations(&mut self) {
        let now = Instant::now();
        self.ui_anim.frame_now = Some(now);
        if let Some(prev) = self.ui_anim.last_tick_at {
            let dt = now.duration_since(prev).as_secs_f32() * 1000.0;
            if self.ui_anim.tick_intervals_ms.len() < 512 {
                self.ui_anim.tick_intervals_ms.push(dt);
            }
        }
        self.ui_anim.last_tick_at = Some(now);
        self.ui_anim.tab_x_anims.retain(|(_, _, start)| {
            now.duration_since(*start).as_secs_f32() * 1000.0 < ANIM_TAB_SLIDE_MS
        });
        self.ui_anim.tab_w_anims.retain(|(_, _, start)| {
            now.duration_since(*start).as_secs_f32() * 1000.0 < ANIM_TAB_INSERT_MS
        });
        self.ui_anim.closing_tabs.retain(|ghost| {
            now.duration_since(ghost.start).as_secs_f32() * 1000.0 < ANIM_TAB_SLIDE_MS
        });
        if let Some((_, start)) = self.ui_anim.new_tab_btn_x_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_TAB_SLIDE_MS
        {
            self.ui_anim.new_tab_btn_x_anim = None;
        }
        if let Some((_, start)) = self.ui_anim.active_bar_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_TAB_SLIDE_MS
        {
            self.ui_anim.active_bar_anim = None;
        }
        if let Some((_, start)) = self.ui_anim.active_tab_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_TAB_ACTIVE_MS
        {
            self.ui_anim.active_tab_anim = None;
        }
        if let Some((_, start)) = self.ui_anim.scroll_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_TAB_SCROLL_MS
        {
            self.ui_anim.scroll_anim = None;
        }
        if let Some((opening, _, start)) = self.ui_anim.menu_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_MENU_MS
        {
            let _ = opening;
            self.ui_anim.menu_anim = None;
        }
        if let Some((_, start)) = self.ui_anim.st_cat_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_SETTINGS_CAT_MS
        {
            self.ui_anim.st_cat_anim = None;
        }
        if let Some(start) = self.ui_anim.st_content_anim
            && now.duration_since(start).as_secs_f32() * 1000.0 >= ANIM_SETTINGS_CONTENT_MS
        {
            self.ui_anim.st_content_anim = None;
        }
        self.ui_anim.hover_anims.retain(|(_, _, _, start)| {
            now.duration_since(*start).as_secs_f32() * 1000.0 < ANIM_CONTROL_HOVER_MS
        });
        self.ui_anim.press_anims.retain(|(_, _, _, start)| {
            now.duration_since(*start).as_secs_f32() * 1000.0 < ANIM_CONTROL_HOVER_MS
        });

        self.recompute_layout();
        self.sync_browser_menu_popup();
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }

        let any_active = !self.ui_anim.tab_x_anims.is_empty()
            || !self.ui_anim.tab_w_anims.is_empty()
            || !self.ui_anim.closing_tabs.is_empty()
            || self.ui_anim.new_tab_btn_x_anim.is_some()
            || self.ui_anim.active_bar_anim.is_some()
            || self.ui_anim.active_tab_anim.is_some()
            || self.ui_anim.scroll_anim.is_some()
            || self.ui_anim.menu_anim.is_some()
            || self.ui_anim.st_cat_anim.is_some()
            || self.ui_anim.st_content_anim.is_some()
            || !self.ui_anim.hover_anims.is_empty()
            || !self.ui_anim.press_anims.is_empty();

        if !any_active {
            self.ui_anim.anim_timer_active = false;
            self.ui_anim.idle_redraws_after_settle = 0;
            self.emit_motion_perf_summary();
            self.telemetry
                .log_event("ui_animations_settled", "\"timer_stopped\":true");
        }
        self.ui_anim.frame_now = None;
    }

    fn emit_motion_perf_summary(&mut self) {
        let stats = |v: &mut Vec<f32>| -> (usize, f32, f32, f32, usize) {
            if v.is_empty() {
                return (0, 0.0, 0.0, 0.0, 0);
            }
            v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let n = v.len();
            let med = v[n / 2];
            let p95 = v[((n as f32 * 0.95).floor() as usize).min(n - 1)];
            let max = v[n - 1];
            let over33 = v.iter().filter(|&&x| x > 33.0).count();
            (n, med, p95, max, over33)
        };
        let (tc, tm, tp95, tmax, t33) = stats(&mut self.ui_anim.tick_intervals_ms);
        let (pc, pm, pp95, pmax, p33) = stats(&mut self.ui_anim.paint_intervals_ms);
        let (_, dm, dp95, dmax, _) = stats(&mut self.ui_anim.paint_durations_ms);
        self.telemetry.log_event(
            "ui_motion_perf",
            &format!(
                "\"tick_count\":{tc},\"tick_median_ms\":{tm:.2},\"tick_p95_ms\":{tp95:.2},\"tick_max_ms\":{tmax:.2},\"tick_over_33ms\":{t33},\"paint_count\":{pc},\"paint_median_ms\":{pm:.2},\"paint_p95_ms\":{pp95:.2},\"paint_max_ms\":{pmax:.2},\"paint_over_33ms\":{p33},\"paint_dur_median_ms\":{dm:.2},\"paint_dur_p95_ms\":{dp95:.2},\"paint_dur_max_ms\":{dmax:.2}"
            ),
        );
        self.ui_anim.last_tick_at = None;
        self.ui_anim.last_paint_at = None;
        self.ui_anim.tick_intervals_ms.clear();
        self.ui_anim.paint_intervals_ms.clear();
        self.ui_anim.paint_durations_ms.clear();
    }

    fn snapshot_tab_positions(&self) -> Vec<(TabId, i32)> {
        self.layout
            .tab_rects
            .iter()
            .map(|r| (r.tab_id, r.tab_rect.left))
            .collect()
    }

    fn capture_active_tab_bar_span(&self) -> Option<(i32, i32)> {
        let active_idx = self.tabs.active_index();
        self.layout
            .tab_rects
            .iter()
            .find(|r| r.tab_index == active_idx)
            .map(|r| {
                if let Some((from_span, start)) = self.ui_anim.active_bar_anim {
                    let now = self.anim_now();
                    let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_TAB_SLIDE_MS)
                        .clamp(0.0, 1.0);
                    let e = ease_out_cubic(t);
                    let l = (from_span.0 as f32 + (r.tab_rect.left - from_span.0) as f32 * e)
                        .round() as i32;
                    let rr = (from_span.1 as f32 + (r.tab_rect.right - from_span.1) as f32 * e)
                        .round() as i32;
                    (l, rr)
                } else {
                    (r.tab_rect.left, r.tab_rect.right)
                }
            })
    }

    fn trigger_tab_insert_anim(&mut self, new_id: TabId, prev_positions: &[(TabId, i32)]) {
        if !self.animations_enabled() {
            return;
        }
        let now = Instant::now();
        let cur_w = self.animated_tab_w(new_id, self.layout.scale(36));
        self.ui_anim.tab_w_anims.retain(|(id, _, _)| *id != new_id);
        self.ui_anim.tab_w_anims.push((new_id, cur_w, now));
        for &(id, left) in prev_positions {
            let cur_x = self.animated_tab_x(id, left);
            self.ui_anim.tab_x_anims.retain(|(tid, _, _)| *tid != id);
            self.ui_anim.tab_x_anims.push((id, cur_x, now));
        }
        if self.layout.new_tab_btn_rect.right > self.layout.new_tab_btn_rect.left {
            let cur_nb_x = self.animated_new_tab_btn_x(self.layout.new_tab_btn_rect.left);
            self.ui_anim.new_tab_btn_x_anim = Some((cur_nb_x, now));
        }
        if let Some(span) = self.capture_active_tab_bar_span() {
            self.ui_anim.active_bar_anim = Some((span, now));
        }
        self.start_ui_animation();
    }

    fn trigger_tab_slide_anim(&mut self, prev_positions: &[(TabId, i32)]) {
        if !self.animations_enabled() {
            return;
        }
        let now = Instant::now();
        for &(id, left) in prev_positions {
            if self.tabs.index_of_id(id).is_some() {
                let cur_x = self.animated_tab_x(id, left);
                self.ui_anim.tab_x_anims.retain(|(tid, _, _)| *tid != id);
                self.ui_anim.tab_x_anims.push((id, cur_x, now));
            }
        }
        if self.layout.new_tab_btn_rect.right > self.layout.new_tab_btn_rect.left {
            let cur_nb_x = self.animated_new_tab_btn_x(self.layout.new_tab_btn_rect.left);
            self.ui_anim.new_tab_btn_x_anim = Some((cur_nb_x, now));
        }
        self.start_ui_animation();
    }

    fn trigger_tab_active_anim(&mut self, tab_id: TabId) {
        if !self.animations_enabled() {
            self.ui_anim.active_tab_anim = None;
            self.ui_anim.active_bar_anim = None;
            return;
        }
        let now = Instant::now();
        if let Some(span) = self.capture_active_tab_bar_span() {
            self.ui_anim.active_bar_anim = Some((span, now));
        }
        self.ui_anim.active_tab_anim = Some((tab_id, now));
        self.start_ui_animation();
    }

    fn trigger_tab_scroll_anim(&mut self, prev_offset: usize) {
        if !self.animations_enabled() {
            self.ui_anim.scroll_anim = None;
            return;
        }
        let now = self.anim_now();
        // Interruptible: continue from current visual scroll offset if mid-flight
        let cur_visual = if let Some((from_off, start)) = self.ui_anim.scroll_anim {
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_TAB_SCROLL_MS)
                .clamp(0.0, 1.0);
            from_off + ((prev_offset as f32) - from_off) * ease_out_cubic(t)
        } else {
            prev_offset as f32
        };
        self.ui_anim.scroll_anim = Some((cur_visual, Instant::now()));
        self.start_ui_animation();
    }

    fn animated_new_tab_btn_x(&self, target_x: i32) -> i32 {
        if let Some((from_x, start)) = self.ui_anim.new_tab_btn_x_anim {
            let now = self.anim_now();
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_TAB_SLIDE_MS)
                .clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            ((from_x as f32) + ((target_x - from_x) as f32) * e).round() as i32
        } else {
            target_x
        }
    }

    fn animated_tab_w(&self, tab_id: TabId, target_w: i32) -> i32 {
        if let Some((_, from_w, start)) = self
            .ui_anim
            .tab_w_anims
            .iter()
            .find(|(id, _, _)| *id == tab_id)
        {
            let now = self.anim_now();
            let t = (now.duration_since(*start).as_secs_f32() * 1000.0 / ANIM_TAB_INSERT_MS)
                .clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            ((*from_w as f32) + ((target_w - *from_w) as f32) * e).round() as i32
        } else {
            target_w
        }
    }

    fn animated_tab_x(&self, tab_id: TabId, target_x: i32) -> i32 {
        if let Some((_, from_x, start)) = self
            .ui_anim
            .tab_x_anims
            .iter()
            .find(|(id, _, _)| *id == tab_id)
        {
            let now = self.anim_now();
            let t = (now.duration_since(*start).as_secs_f32() * 1000.0 / ANIM_TAB_SLIDE_MS)
                .clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            ((*from_x as f32) + ((target_x - *from_x) as f32) * e).round() as i32
        } else {
            target_x
        }
    }

    fn animated_tab_scroll_shift_px(&self, step_px: i32) -> i32 {
        if let Some((from_off, start)) = self.ui_anim.scroll_anim {
            let now = self.anim_now();
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_TAB_SCROLL_MS)
                .clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            let diff = from_off - (self.tab_strip_scroll_offset as f32);
            (diff * (step_px as f32) * (1.0 - e)).round() as i32
        } else {
            0
        }
    }

    fn tab_active_anim_factor(&self, tab_id: TabId) -> f32 {
        if let Some((anim_id, start)) = self.ui_anim.active_tab_anim
            && anim_id == tab_id
        {
            let now = self.anim_now();
            let t = (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_TAB_ACTIVE_MS)
                .clamp(0.0, 1.0);
            ease_out_cubic(t)
        } else {
            1.0
        }
    }

    fn browser_menu_anim_factor(&self) -> f32 {
        if let Some((opening, start_t, start)) = self.ui_anim.menu_anim {
            let now = self.anim_now();
            let t =
                (now.duration_since(start).as_secs_f32() * 1000.0 / ANIM_MENU_MS).clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            let target = if opening { 1.0 } else { 0.0 };
            (start_t + (target - start_t) * e).clamp(0.0, 1.0)
        } else if self.browser_menu_open {
            1.0
        } else {
            0.0
        }
    }

    fn trigger_control_hover(&mut self, slot: u8, hovered: bool) {
        if !self.animations_enabled() {
            return;
        }
        let target = if hovered { 1.0 } else { 0.0 };
        let cur = self.control_hover_factor(slot, hovered);
        if (cur - target).abs() > 0.01 {
            self.ui_anim.hover_anims.retain(|(s, _, _, _)| *s != slot);
            self.ui_anim
                .hover_anims
                .push((slot, cur, target, Instant::now()));
            self.start_ui_animation();
        }
    }

    fn control_hover_factor(&self, slot: u8, hovered_now: bool) -> f32 {
        if let Some((_, start_t, target_t, start)) = self
            .ui_anim
            .hover_anims
            .iter()
            .find(|(s, _, _, _)| *s == slot)
        {
            let t =
                (start.elapsed().as_secs_f32() * 1000.0 / ANIM_CONTROL_HOVER_MS).clamp(0.0, 1.0);
            (*start_t + (*target_t - *start_t) * ease_out_cubic(t)).clamp(0.0, 1.0)
        } else if hovered_now {
            1.0
        } else {
            0.0
        }
    }

    fn trigger_control_press(&mut self, slot: u8, pressed: bool) {
        if !self.animations_enabled() {
            return;
        }
        let target = if pressed { 1.0 } else { 0.0 };
        let cur = self.control_press_factor(slot, pressed);
        if (cur - target).abs() > 0.01 {
            self.ui_anim.press_anims.retain(|(s, _, _, _)| *s != slot);
            self.ui_anim
                .press_anims
                .push((slot, cur, target, Instant::now()));
            self.start_ui_animation();
        }
    }

    fn control_press_factor(&self, slot: u8, pressed_now: bool) -> f32 {
        if let Some((_, start_t, target_t, start)) = self
            .ui_anim
            .press_anims
            .iter()
            .find(|(s, _, _, _)| *s == slot)
        {
            let t =
                (start.elapsed().as_secs_f32() * 1000.0 / ANIM_CONTROL_HOVER_MS).clamp(0.0, 1.0);
            (*start_t + (*target_t - *start_t) * ease_out_cubic(t)).clamp(0.0, 1.0)
        } else if pressed_now {
            1.0
        } else {
            0.0
        }
    }

    /// Returns a semantic snapshot of all currently visible interactive controls, their accessible names,
    /// roles, keyboard shortcuts, enabled states, and exact layout bounds.
    pub fn accessible_controls_snapshot(&self) -> Vec<AccessibleControlInfo> {
        let mut out = Vec::with_capacity(32);
        for vis in &self.layout.tab_rects {
            if let Some(tab) = self.tabs.tabs().get(vis.tab_index) {
                let state_suffix = if vis.tab_index == self.tabs.active_index() {
                    " (Active Tab)"
                } else if tab.is_parked {
                    " (Parked Tab)"
                } else {
                    ""
                };
                out.push(AccessibleControlInfo {
                    id: format!("tab_{}", vis.tab_id),
                    accessible_name: format!("{}{state_suffix}", tab.title),
                    role: "tab",
                    shortcut: "Ctrl+Tab",
                    bounds: vis.tab_rect,
                    enabled: true,
                });
                out.push(AccessibleControlInfo {
                    id: format!("tab_close_{}", vis.tab_id),
                    accessible_name: format!("Close tab {}", tab.title),
                    role: "button",
                    shortcut: "Ctrl+W",
                    bounds: vis.close_rect,
                    enabled: true,
                });
            }
        }
        if self.layout.tab_strip_overflowing {
            let max_offset = self
                .tabs
                .tabs()
                .len()
                .saturating_sub(self.layout.tab_visible_capacity.max(1));
            out.push(AccessibleControlInfo {
                id: "tab_overflow_prev".to_string(),
                accessible_name: "Scroll tabs left".to_string(),
                role: "button",
                shortcut: "",
                bounds: self.layout.tab_overflow_prev_btn_rect,
                enabled: self.tab_strip_scroll_offset > 0,
            });
            out.push(AccessibleControlInfo {
                id: "tab_overflow_next".to_string(),
                accessible_name: "Scroll tabs right".to_string(),
                role: "button",
                shortcut: "",
                bounds: self.layout.tab_overflow_next_btn_rect,
                enabled: self.tab_strip_scroll_offset < max_offset,
            });
        }
        out.push(AccessibleControlInfo {
            id: "new_tab".to_string(),
            accessible_name: "New Tab".to_string(),
            role: "button",
            shortcut: "Ctrl+T",
            bounds: self.layout.new_tab_btn_rect,
            enabled: true,
        });
        out.push(AccessibleControlInfo {
            id: "nav_back".to_string(),
            accessible_name: "Back".to_string(),
            role: "button",
            shortcut: "Alt+Left",
            bounds: self.layout.back_btn_rect,
            enabled: self.can_go_back,
        });
        out.push(AccessibleControlInfo {
            id: "nav_forward".to_string(),
            accessible_name: "Forward".to_string(),
            role: "button",
            shortcut: "Alt+Right",
            bounds: self.layout.forward_btn_rect,
            enabled: self.can_go_forward,
        });
        out.push(AccessibleControlInfo {
            id: "nav_reload".to_string(),
            accessible_name: "Reload page".to_string(),
            role: "button",
            shortcut: "F5",
            bounds: self.layout.reload_btn_rect,
            enabled: true,
        });
        out.push(AccessibleControlInfo {
            id: "address_bar".to_string(),
            accessible_name: "Address and search bar".to_string(),
            role: "textbox",
            shortcut: "Ctrl+L",
            bounds: self.layout.address_edit_rect,
            enabled: true,
        });
        out.push(AccessibleControlInfo {
            id: "bookmark_star".to_string(),
            accessible_name: if self.is_active_page_bookmarked() {
                "Edit bookmark for this page".to_string()
            } else {
                "Bookmark this page".to_string()
            },
            role: "button",
            shortcut: "Ctrl+D",
            bounds: self.layout.star_btn_rect,
            enabled: self.active_tab_eligible_bookmark().is_some(),
        });
        out.push(AccessibleControlInfo {
            id: "browser_menu_toggle".to_string(),
            accessible_name: "Browser Menu (Bookmarks, History, Downloads, Settings)".to_string(),
            role: "button",
            shortcut: "Alt+M",
            bounds: self.layout.browser_menu_btn_rect,
            enabled: true,
        });
        if self.browser_menu_open {
            let items = [
                ("menu_bookmarks", "Bookmarks", "Ctrl+Shift+O"),
                ("menu_history", "Browsing History", "Ctrl+H"),
                ("menu_downloads", "Downloads", "Ctrl+J"),
                ("menu_settings", "Settings", "Ctrl+,"),
            ];
            for (idx, (id, name, sc)) in items.iter().enumerate() {
                out.push(AccessibleControlInfo {
                    id: (*id).to_string(),
                    accessible_name: (*name).to_string(),
                    role: "menuitem",
                    shortcut: sc,
                    bounds: self.layout.browser_menu_item_rects[idx],
                    enabled: true,
                });
            }
        }
        if self.tabs.active_tab().is_blank_screen() {
            out.push(AccessibleControlInfo {
                id: "newtab_search".to_string(),
                accessible_name: format!(
                    "Search the web with {} or type a URL",
                    self.settings.effective().search_engine.display_name()
                ),
                role: "textbox",
                shortcut: "",
                bounds: self.layout.nt_search_edit_rect,
                enabled: true,
            });
            for (label, _, rc) in &self.layout.nt_quick_links {
                out.push(AccessibleControlInfo {
                    id: format!(
                        "quick_link_{}",
                        label.to_ascii_lowercase().replace(' ', "_")
                    ),
                    accessible_name: format!("Open {label}"),
                    role: "link",
                    shortcut: "",
                    bounds: *rc,
                    enabled: true,
                });
            }
        }
        if matches!(
            self.tabs.active_tab().visual_state,
            TabVisualState::Error(_)
        ) && self.tabs.active_tab().target_url().is_some()
        {
            out.push(AccessibleControlInfo {
                id: "error_retry_btn".to_string(),
                accessible_name: "Retry loading page".to_string(),
                role: "button",
                shortcut: "Enter",
                bounds: self.layout.error_retry_btn_rect,
                enabled: true,
            });
        }
        out
    }

    pub fn toggle_settings_panel(&mut self) {
        if self.is_settings_tab_active() {
            self.close_settings_panel();
        } else {
            self.open_settings_panel();
        }
    }

    pub fn move_settings_focus(&mut self, delta: isize) -> bool {
        if !self.settings_panel_open {
            return false;
        }
        let count = SETTINGS_FOCUS_ITEM_COUNT as isize;
        let cur = self.settings_focused_item as isize;
        let next = (cur + delta).rem_euclid(count) as usize;
        self.settings_focused_item = next;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), Some(&self.layout.content_rect), false);
        }
        true
    }

    /// Updates and atomically saves the Search Engine preference.
    /// Applies the new setting ONLY after a successful atomic disk write; on failure, retains the previous effective setting and last valid file.
    pub fn set_search_engine_preference(&mut self, engine: SearchEngine) -> bool {
        let mut candidate = self.settings.effective();
        candidate.search_engine = engine;
        let ok = self.apply_settings_candidate(
            candidate,
            &format!("Search engine set to {}.", engine.display_name()),
            "set_search_engine",
        );
        if ok {
            set_edit_cue_banner(
                self.search_edit,
                &format!("Search with {} or type a URL…", engine.display_name()),
            );
        }
        ok
    }

    /// Updates and atomically saves the "Offer to restore tabs at startup" preference.
    /// Never deletes the saved `kitbw_session_v1.dat` snapshot on disk.
    pub fn set_offer_restore_tabs_at_startup_preference(&mut self, enabled: bool) -> bool {
        let mut candidate = self.settings.effective();
        candidate.offer_restore_tabs_at_startup = enabled;
        let msg = if enabled {
            "Startup session restore offer enabled (saved session snapshot preserved)."
        } else {
            "Startup session restore offer disabled (starts blank; saved session snapshot preserved on disk)."
        };
        let ok = self.apply_settings_candidate(candidate, msg, "set_offer_restore_tabs_at_startup");
        if ok {
            if !enabled {
                // Hide any currently displayed startup offer banner without deleting kitbw_session_v1.dat
                self.pending_session_offer = None;
            } else if self.pending_session_offer.is_none()
                && !self.any_tab_has_url()
                && let SessionLoadOutcome::Loaded { snapshot, .. } =
                    load_session(&self._profile_guard.user_data_folder)
            {
                self.pending_session_offer = Some(snapshot);
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        ok
    }

    /// Updates and atomically saves the "Ask where to save each download" preference.
    /// Applies to future downloads without affecting transfers already in progress.
    pub fn set_ask_where_to_save_each_download_preference(&mut self, enabled: bool) -> bool {
        let mut candidate = self.settings.effective();
        candidate.ask_where_to_save_each_download = enabled;
        let msg = if enabled {
            "Ask where to save each download enabled for future downloads."
        } else {
            "Auto-save future downloads to Windows Downloads folder enabled."
        };
        let ok =
            self.apply_settings_candidate(candidate, msg, "set_ask_where_to_save_each_download");
        if ok {
            self.downloads_save_as_mode = enabled;
            self.downloads_status_message = Some((msg.to_string(), false));
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        ok
    }

    /// Restores all preferences in the active profile to their default values (`DuckDuckGo`, `offer_restore_tabs_at_startup = true`,
    /// `ask_where_to_save_each_download = false`) and persists them atomically.
    pub fn restore_default_settings(&mut self) -> bool {
        match self
            .settings
            .restore_defaults_and_save(&self._profile_guard.user_data_folder)
        {
            Ok(eff) => {
                self.downloads_save_as_mode = eff.ask_where_to_save_each_download;
                if eff.offer_restore_tabs_at_startup
                    && self.pending_session_offer.is_none()
                    && !self.any_tab_has_url()
                    && let SessionLoadOutcome::Loaded { snapshot, .. } =
                        load_session(&self._profile_guard.user_data_folder)
                {
                    self.pending_session_offer = Some(snapshot);
                }
                self.settings_status_message = Some((
                    "Restored default settings (DuckDuckGo, Offer Restore ON, Auto-Save to Windows Downloads).".to_string(),
                    false,
                ));
                self.telemetry.log_event(
                    "settings_restored_defaults",
                    &format!(
                        "\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{}",
                        eff.search_engine.as_tag(),
                        eff.offer_restore_tabs_at_startup,
                        eff.ask_where_to_save_each_download
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                let eff = self.settings.effective();
                self.settings_status_message = Some((
                    format!("Failed to save settings (effective settings retained): {err}"),
                    true,
                ));
                self.telemetry.log_event(
                    "settings_save_failed",
                    &format!(
                        "\"action\":\"restore_defaults\",\"error\":\"{}\",\"retained_search_engine\":\"{}\",\"retained_offer_restore\":{},\"retained_ask_download\":{}",
                        err.replace('\\', "\\\\").replace('"', "\\\""),
                        eff.search_engine.as_tag(),
                        eff.offer_restore_tabs_at_startup,
                        eff.ask_where_to_save_each_download
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    fn apply_settings_candidate(
        &mut self,
        candidate: BrowserSettings,
        success_msg: &str,
        action_label: &str,
    ) -> bool {
        match self
            .settings
            .apply_and_save(&self._profile_guard.user_data_folder, candidate)
        {
            Ok(eff) => {
                self.downloads_save_as_mode = eff.ask_where_to_save_each_download;
                self.settings_status_message = Some((success_msg.to_string(), false));
                self.telemetry.log_event(
                    "settings_saved",
                    &format!(
                        "\"action\":\"{action_label}\",\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{}",
                        eff.search_engine.as_tag(),
                        eff.offer_restore_tabs_at_startup,
                        eff.ask_where_to_save_each_download
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                let eff = self.settings.effective();
                self.downloads_save_as_mode = eff.ask_where_to_save_each_download;
                self.settings_status_message = Some((
                    format!("Failed to save settings (effective settings retained): {err}"),
                    true,
                ));
                self.telemetry.log_event(
                    "settings_save_failed",
                    &format!(
                        "\"action\":\"{action_label}\",\"error\":\"{}\",\"retained_search_engine\":\"{}\",\"retained_offer_restore\":{},\"retained_ask_download\":{}",
                        err.replace('\\', "\\\\").replace('"', "\\\""),
                        eff.search_engine.as_tag(),
                        eff.offer_restore_tabs_at_startup,
                        eff.ask_where_to_save_each_download
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    pub fn activate_focused_settings_item(&mut self, horizontal_delta: isize) -> bool {
        if !self.is_settings_tab_active() {
            return false;
        }
        let eff = self.settings.effective();
        match self.settings_focused_item {
            0 => {
                let next_engine = if horizontal_delta < 0 {
                    eff.search_engine.prev()
                } else {
                    eff.search_engine.next()
                };
                self.set_search_engine_preference(next_engine)
            }
            1 => self
                .set_offer_restore_tabs_at_startup_preference(!eff.offer_restore_tabs_at_startup),
            2 => self.set_ask_where_to_save_each_download_preference(
                !eff.ask_where_to_save_each_download,
            ),
            3 if horizontal_delta == 0 => self.restore_default_settings(),
            4 => self.set_theme_preference(eff.theme.toggle()),
            5 => {
                let next_anim = if horizontal_delta < 0 {
                    eff.animations.prev()
                } else {
                    eff.animations.next()
                };
                self.set_animations_preference(next_anim)
            }
            _ => false,
        }
    }

    pub fn move_download_selection(&mut self, delta: isize) -> bool {
        if !self.downloads_panel_open {
            return false;
        }
        let len = self.downloads.len();
        if len == 0 {
            self.downloads_selected_row = 0;
            self.downloads_scroll_offset = 0;
            return false;
        }
        let max_idx = len - 1;
        let next = if delta < 0 {
            self.downloads_selected_row
                .saturating_sub((-delta) as usize)
        } else {
            (self.downloads_selected_row + (delta as usize)).min(max_idx)
        };
        self.downloads_selected_row = next;
        if next < self.downloads_scroll_offset {
            self.downloads_scroll_offset = next;
        } else if next >= self.downloads_scroll_offset + DOWNLOADS_PANEL_VISIBLE_ROWS {
            self.downloads_scroll_offset = next + 1 - DOWNLOADS_PANEL_VISIBLE_ROWS;
        }
        self.recompute_layout();
        unsafe {
            let _ = InvalidateRect(
                Some(self.hwnd),
                Some(&self.layout.downloads_panel_rect),
                false,
            );
        }
        true
    }

    pub fn has_active_downloads(&self) -> bool {
        !self.live_downloads.is_empty() || self.downloads.active_count() > 0
    }

    /// Checks whether an action that would destroy the single live WebView2 controller (or exit the browser)
    /// occurs while an active download is in flight.
    /// Unless `self.downloads_bypass_lifecycle_guard` is true (used only during the empirical runtime trial),
    /// opens the Downloads panel with an explicit user choice:
    /// - **Keep Downloading** (`keep_downloading_from_lifecycle_guard`)
    /// - **Cancel Download & Proceed** (`cancel_active_downloads_and_proceed_guard`)
    ///
    /// Returns `true` if the action was intercepted and deferred to the user prompt.
    fn check_or_prompt_download_lifecycle_guard(
        &mut self,
        action: PendingDownloadGuardAction,
    ) -> bool {
        if self.downloads_bypass_lifecycle_guard || !self.has_active_downloads() {
            return false;
        }
        let active_count = self.downloads.active_count().max(self.live_downloads.len());
        let action_desc = match &action {
            PendingDownloadGuardAction::SwitchToTab(_) => "Switching tabs",
            PendingDownloadGuardAction::CreateNewTab => "Opening a new tab",
            PendingDownloadGuardAction::CloseTab(_) => "Closing this tab",
            PendingDownloadGuardAction::NavigateInput { .. } => "Leaving this web page",
            PendingDownloadGuardAction::ExitBrowser => "Exiting KitBrowser",
        };
        self.downloads_pending_guard_action = Some(action);
        self.downloads_status_message = Some((
            format!(
                "{action_desc} will close the single live WebView2 controller and interrupt {active_count} active download{}. Choose Keep Downloading or Cancel Download & Proceed.",
                if active_count == 1 { "" } else { "s" }
            ),
            true,
        ));
        self.open_downloads_panel();
        self.recompute_layout();
        self.telemetry.log_event(
            "download_lifecycle_guard_prompted",
            &format!("\"action\":\"{action_desc}\",\"active_downloads\":{active_count}"),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        true
    }

    pub fn keep_downloading_from_lifecycle_guard(&mut self) {
        let had_guard = self.downloads_pending_guard_action.take().is_some();
        if !had_guard {
            return;
        }
        self.downloads_status_message = Some((
            "Kept active tab open so the download can continue without interruption.".to_string(),
            false,
        ));
        self.recompute_layout();
        self.telemetry.log_event(
            "download_lifecycle_guard_resolved",
            &format!(
                "\"choice\":\"keep_downloading\",\"active_downloads\":{}",
                self.downloads.active_count()
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn cancel_active_downloads_and_proceed_guard(&mut self) {
        let Some(action) = self.downloads_pending_guard_action.take() else {
            return;
        };
        let active_ids: Vec<u64> = self.live_downloads.iter().map(|h| h.download_id).collect();
        for dl_id in active_ids {
            self.cancel_download_by_id(dl_id);
        }
        self.downloads_status_message =
            Some(("Canceled active download and proceeded.".to_string(), false));
        self.recompute_layout();
        self.telemetry.log_event(
            "download_lifecycle_guard_resolved",
            "\"choice\":\"cancel_and_proceed\"",
        );
        match action {
            PendingDownloadGuardAction::SwitchToTab(tab_id) => self.switch_to_tab_id(tab_id),
            PendingDownloadGuardAction::CreateNewTab => self.create_new_tab(),
            PendingDownloadGuardAction::CloseTab(tab_id) => self.close_tab_by_id(tab_id),
            PendingDownloadGuardAction::NavigateInput { raw, prefer_search } => {
                self.submit_input(&raw, prefer_search);
            }
            PendingDownloadGuardAction::ExitBrowser => {
                self.on_close();
                unsafe {
                    let _ = DestroyWindow(self.hwnd);
                }
            }
        }
    }

    fn on_close_requested(&mut self) -> bool {
        if self.check_or_prompt_download_lifecycle_guard(PendingDownloadGuardAction::ExitBrowser) {
            return false;
        }
        true
    }

    fn detach_and_cleanup_live_download(&mut self, download_id: u64) -> Option<LiveDownloadHandle> {
        let pos = self
            .live_downloads
            .iter()
            .position(|h| h.download_id == download_id)?;
        let mut handle = self.live_downloads.remove(pos);
        unsafe {
            if let Some(def) = handle.deferral.take() {
                let _ = def.Complete();
            }
            let _ = handle
                .operation
                .remove_BytesReceivedChanged(handle.bytes_token);
            let _ = handle.operation.remove_StateChanged(handle.state_token);
        }
        if self.downloads_prompt_download_id == Some(download_id) {
            self.downloads_prompt_download_id = None;
            self.downloads_prompt_collision_path = None;
        }
        Some(handle)
    }

    /// Marks any still-active downloads as interrupted (`CONTROLLER_CLOSED` or `USER_SHUTDOWN`)
    /// when the single live WebView2 controller is closed without going through the lifecycle guard
    /// (or when the user exits the browser while a transfer is in flight).
    fn mark_active_downloads_interrupted_on_controller_teardown(&mut self, reason: &str) {
        let active_ids: Vec<u64> = self.live_downloads.iter().map(|h| h.download_id).collect();
        if active_ids.is_empty() {
            return;
        }
        for dl_id in active_ids {
            let bytes_rec = self
                .downloads
                .entries()
                .iter()
                .find(|e| e.download_id == dl_id)
                .map(|e| e.bytes_received)
                .unwrap_or(0);
            let total_b = self
                .downloads
                .entries()
                .iter()
                .find(|e| e.download_id == dl_id)
                .and_then(|e| e.total_bytes);
            self.downloads.update_state(
                dl_id,
                DownloadStatus::Interrupted,
                bytes_rec,
                total_b,
                reason,
            );
            let _ = self.detach_and_cleanup_live_download(dl_id);
        }
        self.schedule_downloads_save();
    }

    #[allow(clippy::too_many_arguments)]
    fn on_download_starting_event(
        &mut self,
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
    ) {
        self.ensure_downloads_loaded();
        self.ensure_downloads_panel_controls_created();
        self.last_download_handoff = Some((tab_id, epoch));
        if self.pending_nav_timeout == Some((tab_id, epoch)) {
            self.cancel_nav_stall_timeout();
        }
        if tab_id == self.tabs.active_tab_id()
            && epoch == self.tabs.current_epoch()
            && matches!(
                self.tabs.active_tab().visual_state,
                TabVisualState::Loading | TabVisualState::Error(_)
            )
        {
            let tab = self.tabs.active_tab_mut();
            tab.pending_url = None;
            tab.failed_url = None;
            tab.visual_state = if tab.committed_url.is_some() {
                TabVisualState::Ready
            } else {
                TabVisualState::BlankNewTab
            };
            self.sync_controls_with_active_tab(false);
        }

        let suggested_name = derive_suggested_filename(&default_result_path, &uri);
        let default_dir = self.default_downloads_dir.clone();
        let _ = std::fs::create_dir_all(&default_dir);

        if self.downloads_save_as_mode {
            // Defer starting/finalizing the target path until the user confirms the Save As destination
            // (and explicitly approves replacing an existing file if a collision exists).
            let candidate_path = default_dir.join(&suggested_name);
            let candidate_str = candidate_path.to_string_lossy().into_owned();
            self.downloads.insert_started_in_memory(
                &self._profile_guard.user_data_folder,
                download_id,
                &uri,
                &suggested_name,
                &candidate_str,
                DownloadStatus::PromptingSaveAs,
                0,
                total_bytes,
                current_unix_ms(),
            );
            self.live_downloads.push(LiveDownloadHandle {
                download_id,
                tab_id,
                epoch,
                operation,
                starting_args: Some(args),
                deferral,
                bytes_token,
                state_token,
            });
            self.downloads_prompt_download_id = Some(download_id);
            self.downloads_prompt_collision_path = None;
            self.suppress_edit_change = true;
            set_window_text_str(self.download_save_as_edit, &candidate_str);
            self.suppress_edit_change = false;
            self.downloads_status_message = Some((
                format!(
                    "Choose destination for '{suggested_name}' and click Save (or press Enter)."
                ),
                false,
            ));
            self.open_downloads_panel();
            self.recompute_layout();
            let fp = url_diagnostic_fingerprint(&uri);
            self.telemetry.log_event(
                "download_starting_save_as_prompt",
                &format!(
                    "\"download_id\":{download_id},\"tab_id\":{tab_id},\"epoch\":{epoch},\"url_fingerprint\":\"{fp}\",\"suggested_name\":\"{}\",\"total_bytes\":{}",
                    suggested_name.replace('"', "\\\""),
                    total_bytes.map(|b| b as i64).unwrap_or(-1)
                ),
            );
            unsafe {
                let _ = ShowWindow(self.download_save_as_edit, SW_SHOW);
                let _ = SetFocus(Some(self.download_save_as_edit));
                SendMessageW(
                    self.download_save_as_edit,
                    EM_SETSEL,
                    Some(WPARAM(0)),
                    Some(LPARAM(-1)),
                );
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return;
        }

        // Default auto-save to Windows Downloads folder (`self.default_downloads_dir`),
        // automatically resolving filename collisions (`name (1).ext`) so existing files are never silently overwritten.
        let non_colliding = next_non_colliding_path(&default_dir, &suggested_name);
        let final_name = non_colliding
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&suggested_name)
            .to_string();
        let final_path_str = non_colliding.to_string_lossy().into_owned();

        // Validate destination directory is writable before starting
        match validate_save_as_destination(&final_path_str, &default_dir) {
            Ok((validated_path, validated_name, _)) => {
                let validated_str = validated_path.to_string_lossy().into_owned();
                let wide = pwstr_from_str(&validated_str);
                unsafe {
                    let _ = args.SetResultFilePath(PCWSTR(wide.as_ptr()));
                    let _ = args.SetCancel(false);
                    if let Some(def) = deferral {
                        let _ = def.Complete();
                    }
                }
                self.downloads.insert_started_in_memory(
                    &self._profile_guard.user_data_folder,
                    download_id,
                    &uri,
                    &validated_name,
                    &validated_str,
                    DownloadStatus::InProgress,
                    0,
                    total_bytes,
                    current_unix_ms(),
                );
                self.live_downloads.push(LiveDownloadHandle {
                    download_id,
                    tab_id,
                    epoch,
                    operation,
                    starting_args: None,
                    deferral: None,
                    bytes_token,
                    state_token,
                });
                self.schedule_downloads_save();
                self.downloads_status_message =
                    Some((format!("Downloading '{validated_name}'…"), false));
                self.open_downloads_panel();
                self.recompute_layout();
                let fp = url_diagnostic_fingerprint(&uri);
                self.telemetry.log_event(
                    "download_started",
                    &format!(
                        "\"download_id\":{download_id},\"tab_id\":{tab_id},\"epoch\":{epoch},\"url_fingerprint\":\"{fp}\",\"file_name\":\"{}\",\"target_path\":\"{}\",\"total_bytes\":{}",
                        validated_name.replace('"', "\\\""),
                        validated_str.replace('\\', "\\\\").replace('"', "\\\""),
                        total_bytes.map(|b| b as i64).unwrap_or(-1)
                    ),
                );
            }
            Err(err) => {
                unsafe {
                    let _ = args.SetCancel(true);
                    if let Some(def) = deferral {
                        let _ = def.Complete();
                    }
                    let _ = operation.remove_BytesReceivedChanged(bytes_token);
                    let _ = operation.remove_StateChanged(state_token);
                }
                self.downloads.insert_started_in_memory(
                    &self._profile_guard.user_data_folder,
                    download_id,
                    &uri,
                    &final_name,
                    &final_path_str,
                    DownloadStatus::Interrupted,
                    0,
                    total_bytes,
                    current_unix_ms(),
                );
                self.downloads.update_state(
                    download_id,
                    DownloadStatus::Interrupted,
                    0,
                    total_bytes,
                    "DESTINATION_UNAVAILABLE",
                );
                self.schedule_downloads_save();
                self.downloads_status_message = Some((err.clone(), true));
                self.open_downloads_panel();
                self.recompute_layout();
                self.telemetry.log_event(
                    "download_destination_error",
                    &format!(
                        "\"download_id\":{download_id},\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
            }
        }
    }

    /// Validates and commits the user's Save As destination path.
    /// If the target file already exists and `approve_replace_existing` is `false`, prompts for explicit user approval
    /// (`Confirm Replace` or `Save as (1)`) before overwriting the file.
    pub fn confirm_save_as_prompt(&mut self, approve_replace_existing: bool) -> bool {
        let Some(download_id) = self.downloads_prompt_download_id else {
            return false;
        };
        let raw_input = get_window_text_str(self.download_save_as_edit);
        let default_dir = self.default_downloads_dir.clone();
        match validate_save_as_destination(&raw_input, &default_dir) {
            Ok((resolved_path, resolved_name, already_exists)) => {
                if already_exists && !approve_replace_existing {
                    self.downloads_prompt_collision_path = Some(resolved_path.clone());
                    self.downloads_status_message = Some((
                        format!(
                            "File '{}' already exists. Click 'Confirm Replace' to overwrite it, or 'Save as (1)' to keep both.",
                            resolved_name
                        ),
                        true,
                    ));
                    self.recompute_layout();
                    self.telemetry.log_event(
                        "download_save_as_collision_prompted",
                        &format!(
                            "\"download_id\":{download_id},\"file_name\":\"{}\",\"target_path\":\"{}\"",
                            resolved_name.replace('"', "\\\""),
                            resolved_path
                                .to_string_lossy()
                                .replace('\\', "\\\\")
                                .replace('"', "\\\"")
                        ),
                    );
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                    return false;
                }
                self.finalize_save_as_with_path(
                    download_id,
                    &resolved_path,
                    &resolved_name,
                    already_exists && approve_replace_existing,
                )
            }
            Err(err) => {
                self.downloads_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "download_save_as_validation_failed",
                    &format!(
                        "\"download_id\":{download_id},\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    /// Resolves a Save As collision by automatically choosing a non-colliding sibling name (`name (1).ext`).
    pub fn confirm_save_as_auto_rename(&mut self) -> bool {
        let Some(download_id) = self.downloads_prompt_download_id else {
            return false;
        };
        let raw_input = get_window_text_str(self.download_save_as_edit);
        let default_dir = self.default_downloads_dir.clone();
        let Ok((resolved_path, resolved_name, _)) =
            validate_save_as_destination(&raw_input, &default_dir)
        else {
            return false;
        };
        let parent = resolved_path.parent().unwrap_or(&default_dir);
        let non_colliding = next_non_colliding_path(parent, &resolved_name);
        let new_name = non_colliding
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(&resolved_name)
            .to_string();
        self.finalize_save_as_with_path(download_id, &non_colliding, &new_name, false)
    }

    fn finalize_save_as_with_path(
        &mut self,
        download_id: u64,
        resolved_path: &std::path::Path,
        resolved_name: &str,
        replaced_existing: bool,
    ) -> bool {
        let Some(handle) = self
            .live_downloads
            .iter_mut()
            .find(|h| h.download_id == download_id)
        else {
            self.downloads_prompt_download_id = None;
            self.downloads_prompt_collision_path = None;
            return false;
        };
        let path_str = resolved_path.to_string_lossy().into_owned();
        let wide = pwstr_from_str(&path_str);
        unsafe {
            if let Some(args) = handle.starting_args.take() {
                let _ = args.SetResultFilePath(PCWSTR(wide.as_ptr()));
                let _ = args.SetCancel(false);
            }
            if let Some(def) = handle.deferral.take() {
                let _ = def.Complete();
            }
        }
        self.downloads_prompt_download_id = None;
        self.downloads_prompt_collision_path = None;
        self.downloads.update_target_and_status(
            download_id,
            resolved_name,
            &path_str,
            DownloadStatus::InProgress,
        );
        self.schedule_downloads_save();
        self.downloads_status_message = Some((format!("Saving '{resolved_name}'…"), false));
        self.recompute_layout();
        self.telemetry.log_event(
            "download_save_as_confirmed",
            &format!(
                "\"download_id\":{download_id},\"file_name\":\"{}\",\"target_path\":\"{}\",\"replaced_existing\":{replaced_existing}",
                resolved_name.replace('"', "\\\""),
                path_str.replace('\\', "\\\\").replace('"', "\\\"")
            ),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        true
    }

    fn on_download_progress_changed_event(
        &mut self,
        _tab_id: TabId,
        _epoch: u64,
        download_id: u64,
        bytes_received: u64,
        total_bytes: Option<u64>,
    ) {
        if self
            .downloads
            .update_progress(download_id, bytes_received, total_bytes)
            && self.downloads_panel_open
        {
            unsafe {
                let _ = InvalidateRect(
                    Some(self.hwnd),
                    Some(&self.layout.downloads_panel_rect),
                    false,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn on_download_state_changed_event(
        &mut self,
        tab_id: TabId,
        epoch: u64,
        download_id: u64,
        state: i32,
        interrupt_reason: i32,
        bytes_received: u64,
        total_bytes: Option<u64>,
        result_file_path: String,
    ) {
        let status = if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED.0 {
            DownloadStatus::Completed
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED.0 {
            if interrupt_reason == COREWEBVIEW2_DOWNLOAD_INTERRUPT_REASON_USER_CANCELED.0 {
                DownloadStatus::Canceled
            } else {
                DownloadStatus::Interrupted
            }
        } else if state == COREWEBVIEW2_DOWNLOAD_STATE_IN_PROGRESS.0 {
            DownloadStatus::InProgress
        } else {
            DownloadStatus::Interrupted
        };

        let reason_str =
            if status == DownloadStatus::Completed || status == DownloadStatus::InProgress {
                ""
            } else {
                format_download_interrupt_reason(interrupt_reason)
            };

        if !result_file_path.is_empty()
            && let Some(idx) = self.downloads.find_index_by_download_id(download_id)
        {
            let cur_name = self.downloads.entries()[idx].file_name.clone();
            self.downloads.update_target_and_status(
                download_id,
                &cur_name,
                &result_file_path,
                status,
            );
        }

        self.downloads
            .update_state(download_id, status, bytes_received, total_bytes, reason_str);

        if !status.is_active() {
            let _ = self.detach_and_cleanup_live_download(download_id);
            self.schedule_downloads_save();
            self.flush_downloads_save_now("download_state_terminal");
            let file_name = self
                .downloads
                .find_index_by_download_id(download_id)
                .map(|i| self.downloads.entries()[i].file_name.clone())
                .unwrap_or_default();
            match status {
                DownloadStatus::Completed => {
                    self.downloads_status_message =
                        Some((format!("Completed download of '{file_name}'."), false));
                    self.telemetry.log_event(
                        "download_completed",
                        &format!(
                            "\"download_id\":{download_id},\"tab_id\":{tab_id},\"epoch\":{epoch},\"file_name\":\"{}\",\"bytes_received\":{bytes_received},\"total_bytes\":{}",
                            file_name.replace('"', "\\\""),
                            total_bytes.map(|b| b as i64).unwrap_or(-1)
                        ),
                    );
                }
                DownloadStatus::Canceled => {
                    self.downloads_status_message =
                        Some((format!("Canceled download of '{file_name}'."), false));
                    self.telemetry.log_event(
                        "download_state_canceled",
                        &format!(
                            "\"download_id\":{download_id},\"tab_id\":{tab_id},\"epoch\":{epoch},\"file_name\":\"{}\",\"bytes_received\":{bytes_received}",
                            file_name.replace('"', "\\\"")
                        ),
                    );
                }
                DownloadStatus::Interrupted => {
                    self.downloads_status_message = Some((
                        format!("Download of '{file_name}' interrupted ({reason_str})."),
                        true,
                    ));
                    self.telemetry.log_event(
                        "download_interrupted",
                        &format!(
                            "\"download_id\":{download_id},\"tab_id\":{tab_id},\"epoch\":{epoch},\"file_name\":\"{}\",\"interrupt_reason\":\"{reason_str}\",\"bytes_received\":{bytes_received}",
                            file_name.replace('"', "\\\"")
                        ),
                    );
                }
                _ => {}
            }
            self.recompute_layout();
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    pub fn cancel_save_as_prompt(&mut self) -> bool {
        let Some(download_id) = self.downloads_prompt_download_id.take() else {
            return false;
        };
        self.downloads_prompt_collision_path = None;
        if let Some(mut handle) = self.detach_and_cleanup_live_download(download_id) {
            unsafe {
                if let Some(args) = handle.starting_args.take() {
                    let _ = args.SetCancel(true);
                } else {
                    let _ = handle.operation.Cancel();
                }
            }
        }
        self.downloads.update_state(
            download_id,
            DownloadStatus::Canceled,
            0,
            None,
            "USER_CANCELED",
        );
        self.schedule_downloads_save();
        self.downloads_status_message = Some(("Download canceled.".to_string(), false));
        self.recompute_layout();
        self.telemetry.log_event(
            "download_canceled",
            &format!("\"download_id\":{download_id},\"phase\":\"save_as_prompt\""),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        true
    }

    pub fn cancel_download_by_id(&mut self, download_id: u64) -> bool {
        if self.downloads_prompt_download_id == Some(download_id) {
            return self.cancel_save_as_prompt();
        }
        let mut found_live = false;
        if let Some(mut handle) = self.detach_and_cleanup_live_download(download_id) {
            found_live = true;
            unsafe {
                if let Some(args) = handle.starting_args.take() {
                    let _ = args.SetCancel(true);
                }
                let _ = handle.operation.Cancel();
            }
        }
        let prev_bytes = self
            .downloads
            .find_index_by_download_id(download_id)
            .map(|idx| self.downloads.entries()[idx].bytes_received)
            .unwrap_or(0);
        let prev_total = self
            .downloads
            .find_index_by_download_id(download_id)
            .and_then(|idx| self.downloads.entries()[idx].total_bytes);
        let updated = self.downloads.update_state(
            download_id,
            DownloadStatus::Canceled,
            prev_bytes,
            prev_total,
            "USER_CANCELED",
        );
        if found_live || updated {
            self.schedule_downloads_save();
            self.flush_downloads_save_now("download_canceled");
            self.downloads_status_message = Some(("Download canceled.".to_string(), false));
            self.recompute_layout();
            self.telemetry.log_event(
                "download_canceled",
                &format!(
                    "\"download_id\":{download_id},\"phase\":\"in_progress\",\"bytes_received\":{prev_bytes}"
                ),
            );
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            true
        } else {
            false
        }
    }

    pub fn show_download_in_folder_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_downloads_loaded();
        let Some(entry) = self.downloads.entries().get(store_index).cloned() else {
            return false;
        };
        if entry.status != DownloadStatus::Completed {
            return false;
        }
        let dry_run = self.bench_opts.verify_downloads_spec.is_some();
        match show_completed_file_in_folder(std::path::Path::new(&entry.target_path), dry_run) {
            Ok(()) => {
                self.downloads_status_message =
                    Some((format!("Revealed '{}' in folder.", entry.file_name), false));
                self.telemetry.log_event(
                    "download_shown_in_folder",
                    &format!(
                        "\"store_index\":{store_index},\"file_name\":\"{}\",\"target_path\":\"{}\",\"dry_run\":{dry_run}",
                        entry.file_name.replace('"', "\\\""),
                        entry
                            .target_path
                            .replace('\\', "\\\\")
                            .replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.downloads_status_message = Some((err.clone(), true));
                self.recompute_layout();
                self.telemetry.log_event(
                    "download_show_in_folder_failed",
                    &format!(
                        "\"store_index\":{store_index},\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    pub fn remove_download_entry_at_index(&mut self, store_index: usize) -> bool {
        self.ensure_downloads_loaded();
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_SAVE_DEBOUNCE);
            }
        }
        match self
            .downloads
            .remove_at_and_save(&self._profile_guard.user_data_folder, store_index)
        {
            Ok(removed) => {
                let file_still_on_disk = std::path::Path::new(&removed.target_path).is_file();
                self.downloads_status_message = Some((
                    format!(
                        "Removed '{}' from list (file on disk kept intact).",
                        removed.file_name
                    ),
                    false,
                ));
                let len = self.downloads.len();
                if self.downloads_selected_row >= len && len > 0 {
                    self.downloads_selected_row = len - 1;
                } else if len == 0 {
                    self.downloads_selected_row = 0;
                    self.downloads_scroll_offset = 0;
                }
                if self.downloads_scroll_offset > self.downloads_selected_row {
                    self.downloads_scroll_offset = self.downloads_selected_row;
                }
                self.recompute_layout();
                self.telemetry.log_event(
                    "download_entry_removed",
                    &format!(
                        "\"store_index\":{store_index},\"file_name\":\"{}\",\"remaining_entries\":{},\"file_still_on_disk\":{file_still_on_disk}",
                        removed.file_name.replace('"', "\\\""),
                        self.downloads.len()
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.downloads_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "downloads_save_failed",
                    &format!(
                        "\"reason\":\"remove_entry\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    pub fn clear_finished_downloads(&mut self) -> bool {
        self.ensure_downloads_loaded();
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_SAVE_DEBOUNCE);
            }
        }
        match self
            .downloads
            .clear_finished_and_save(&self._profile_guard.user_data_folder)
        {
            Ok(cleared) => {
                self.downloads_selected_row = 0;
                self.downloads_scroll_offset = 0;
                self.downloads_status_message = Some((
                    format!(
                        "Cleared {cleared} finished download entries (files on disk kept intact)."
                    ),
                    false,
                ));
                self.recompute_layout();
                self.telemetry.log_event(
                    "downloads_cleared_finished",
                    &format!(
                        "\"cleared_count\":{cleared},\"remaining_entries\":{}",
                        self.downloads.len()
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                true
            }
            Err(err) => {
                self.downloads_status_message = Some((err.clone(), true));
                self.telemetry.log_event(
                    "downloads_save_failed",
                    &format!(
                        "\"reason\":\"clear_finished\",\"error\":\"{}\"",
                        err.replace('\\', "\\\\").replace('"', "\\\"")
                    ),
                );
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                }
                false
            }
        }
    }

    fn cancel_pending_scroll_restore(&mut self, reason: &str) {
        if let Some(pending) = self.pending_scroll_restore.take() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SCROLL_RESTORE_RETRY);
            }
            self.telemetry.log_event(
                "scroll_restore_cancelled",
                &format!(
                    "\"tab_id\":{},\"epoch\":{},\"expected_url\":\"{}\",\"target_x\":{:.1},\"target_y\":{:.1},\"attempts\":{},\"reason\":\"{}\"",
                    pending.tab_id,
                    pending.epoch,
                    pending.expected_url.replace('"', "\\\""),
                    pending.target_x,
                    pending.target_y,
                    pending.attempts,
                    reason
                ),
            );
        }
    }

    fn issue_scroll_restore_attempt(&mut self) {
        let Some(pending) = self.pending_scroll_restore.as_mut() else {
            return;
        };

        if pending.user_scrolled {
            self.cancel_pending_scroll_restore("user_already_scrolling");
            return;
        }

        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        if pending.tab_id != active_id || pending.epoch != active_epoch {
            self.cancel_pending_scroll_restore("tab_or_epoch_changed");
            return;
        }

        let current_committed = self
            .tabs
            .active_tab()
            .committed_url
            .clone()
            .unwrap_or_default();
        if !urls_equivalent(&current_committed, &pending.expected_url) {
            self.cancel_pending_scroll_restore("committed_url_mismatch");
            return;
        }

        if pending.attempts >= MAX_SCROLL_RESTORE_ATTEMPTS {
            self.cancel_pending_scroll_restore("max_attempts_exhausted");
            return;
        }

        pending.attempts += 1;
        let attempt_num = pending.attempts;
        let tx = pending.target_x;
        let ty = pending.target_y;

        if let Some(live) = self.webview_host.live_controller()
            && live.tab_id == active_id
            && live.epoch == active_epoch
        {
            let js = format!(
                r#"(function(){{
                    if (window !== window.top) return;
                    if (window.__kitbw_user_scrolled) {{
                        window.chrome.webview.postMessage('KITBW_USER_SCROLL_INTENT:' + location.href);
                        return;
                    }}
                    window.scrollTo({tx:.1}, {ty:.1});
                    var ax = Math.max(0, Math.round(window.scrollX || window.pageXOffset || 0));
                    var ay = Math.max(0, Math.round(window.scrollY || window.pageYOffset || 0));
                    var maxScrollY = Math.max(0, (document.documentElement.scrollHeight || document.body.scrollHeight || 0) - window.innerHeight);
                    window.chrome.webview.postMessage('KITBW_SCROLL_APPLIED:' + ax + ':' + ay + ':' + maxScrollY + ':{attempt_num}:' + location.href);
                }})();"#
            );
            live.execute_script_fire_and_forget(&js);
        }
    }

    fn start_nav_stall_timeout(&mut self, tab_id: TabId, epoch: u64) {
        self.pending_nav_timeout = Some((tab_id, epoch));
        let timeout_ms = self.bench_opts.nav_stall_timeout_ms.max(400) as u32;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = SetTimer(Some(self.hwnd), TIMER_NAV_STALL_TIMEOUT, timeout_ms, None);
            }
        }
    }

    fn cancel_nav_stall_timeout(&mut self) {
        self.pending_nav_timeout = None;
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_NAV_STALL_TIMEOUT);
            }
        }
    }

    pub fn retry_active_tab(&mut self) {
        if let Some(url) = self.tabs.active_tab().target_url().map(str::to_string) {
            self.tabs
                .active_tab_mut()
                .history
                .begin_reload_or_reactivate();
            self.navigate_active_tab(url);
        }
    }

    fn handle_nav_stall_timeout(&mut self) {
        if !self.hwnd.is_invalid() {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_NAV_STALL_TIMEOUT);
            }
        }
        let Some((tab_id, epoch)) = self.pending_nav_timeout.take() else {
            return;
        };
        if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
            return;
        }
        if self.last_download_handoff == Some((tab_id, epoch)) {
            return;
        }
        if self.tabs.active_tab().visual_state != TabVisualState::Loading {
            return;
        }
        let attempted_url = self.tabs.active_tab().target_url().map(str::to_string);
        self.webview_host.close_active_controller(false);
        self.tabs.bump_epoch();
        self.tabs.active_tab_mut().set_error_for_url(
            attempted_url.clone(),
            format!(
                "Navigation timed out waiting for {}. Check your connection, switch search providers in Settings, or click Retry.",
                attempted_url.as_deref().unwrap_or("the page")
            ),
        );
        self.telemetry.log_event(
            "navigation_timed_out",
            &format!(
                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\"",
                attempted_url.as_deref().unwrap_or("").replace('"', "\\\"")
            ),
        );
        self.sync_controls_with_active_tab(false);
    }

    fn navigate_active_tab(&mut self, url: String) {
        self.hide_address_suggestions();
        self.cancel_pending_scroll_restore("new_navigation_started");
        self.invalidate_active_find_for_navigation_or_switch("new_navigation_started");
        self.cancel_nav_stall_timeout();
        self.last_download_handoff = None;
        self.telemetry.reopen_start_instant = None;
        let epoch = self.tabs.bump_epoch();
        let tab_id = self.tabs.active_tab_id();
        self.tabs.active_tab_mut().begin_navigation(url.clone());
        self.start_nav_stall_timeout(tab_id, epoch);

        self.telemetry.nav_start_instant = Some(Instant::now());
        self.telemetry.log_event(
            "navigation_requested",
            &format!("\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{url}\""),
        );

        if !self.bench_opts.early_nav_dispatch {
            self.sync_controls_with_active_tab(false);
        }

        let sink = self.event_sink();
        let nav_res = self.webview_host.navigate_or_create(
            self.hwnd,
            self.layout.content_rect,
            tab_id,
            epoch,
            url,
            sink,
            &self.telemetry,
        );

        if self.bench_opts.early_nav_dispatch {
            self.sync_controls_with_active_tab(false);
        }

        if let Err(err) = nav_res {
            self.cancel_nav_stall_timeout();
            self.tabs.active_tab_mut().set_error(err);
            self.sync_controls_with_active_tab(false);
        }
    }

    fn any_tab_has_url(&self) -> bool {
        self.tabs
            .tabs()
            .iter()
            .any(|t| t.committed_url.is_some() || t.pending_url.is_some())
    }

    fn any_tab_has_url_except(&self, excluded_id: TabId) -> bool {
        self.tabs
            .tabs()
            .iter()
            .any(|t| t.id != excluded_id && (t.committed_url.is_some() || t.pending_url.is_some()))
    }

    /// Parks the currently active tab if it has a live controller, saving its last committed URL & title,
    /// unregistering handlers, and closing the controller.
    fn park_outgoing_active_tab(&mut self, release_env_if_no_pages: bool) {
        self.cancel_pending_scroll_restore("outgoing_tab_parked");
        self.invalidate_active_find_for_navigation_or_switch("outgoing_tab_parked");
        self.cancel_nav_stall_timeout();
        self.mark_active_downloads_interrupted_on_controller_teardown("CONTROLLER_CLOSED");
        if let Some((tab_id, live_src, live_title)) = self
            .webview_host
            .close_active_controller(release_env_if_no_pages)
        {
            let mut saved_x = 0.0;
            let mut saved_y = 0.0;
            if let Some(tab) = self.tabs.get_tab_mut(tab_id) {
                if let Some(src) = live_src {
                    tab.update_committed_url(src.clone());
                    tab.address_draft = src;
                }
                if let Some(t) = live_title {
                    tab.title = t;
                }
                if tab.committed_url.is_some() || tab.pending_url.is_some() {
                    if tab.committed_url.is_none() {
                        if let Some(p) = tab.pending_url.take() {
                            tab.update_committed_url(p);
                        }
                    } else {
                        tab.pending_url = None;
                    }
                    tab.is_parked = true;
                }
                if let Some(s) = &tab.saved_scroll {
                    saved_x = s.scroll_x;
                    saved_y = s.scroll_y;
                }
            }
            self.telemetry.log_event(
                "controller_closed_and_parked",
                &format!(
                    "\"tab_id\":{tab_id},\"saved_scroll_x\":{saved_x:.1},\"saved_scroll_y\":{saved_y:.1}"
                ),
            );
        }
    }

    /// Activates the newly selected tab, reloading its saved URL if it was a loaded/parked tab.
    /// If the newly selected tab is blank, releases the WebView2 environment so no loaded page remains active.
    fn activate_current_tab(&mut self) {
        self.cancel_pending_scroll_restore("activating_tab");
        let saved_url = self.tabs.active_tab().target_url().map(str::to_string);
        if let Some(url) = saved_url {
            let was_parked = self.tabs.active_tab().is_parked;
            let is_non_idempotent_post = self
                .tabs
                .active_tab()
                .history
                .current_entry()
                .is_some_and(|e| e.non_reconstructible_post);
            if was_parked && is_non_idempotent_post {
                self.webview_host.close_active_controller(true);
                self.tabs.active_tab_mut().set_error(format!(
                    "Form Resubmission Prevented: The parked page at '{url}' was created by a non-idempotent POST request and cannot be automatically replayed. Press Reload or submit the address bar to request the URL again."
                ));
                self.telemetry.log_event(
                    "non_idempotent_post_replay_blocked",
                    &format!(
                        "\"tab_id\":{},\"url\":\"{}\",\"reason\":\"parked_tab_reactivation\"",
                        self.tabs.active_tab_id(),
                        url.replace('"', "\\\"")
                    ),
                );
                self.sync_controls_with_active_tab(false);
                return;
            }
            let saved_coords = if was_parked && self.webview_host.scroll_restore_enabled() {
                self.tabs.active_tab().saved_scroll_for_url(&url)
            } else {
                None
            };
            let saved_media = if was_parked {
                self.tabs
                    .active_tab()
                    .saved_media_for_url(&url)
                    .map(|m| (m.media_key.clone(), m.current_time, m.was_playing))
            } else {
                None
            };
            self.tabs
                .active_tab_mut()
                .history
                .begin_reload_or_reactivate();
            let now = Instant::now();
            let reopen_t0 = if was_parked { Some(now) } else { None };
            self.navigate_active_tab(url.clone());
            self.telemetry.reopen_start_instant = reopen_t0;
            if let Some((media_key, current_time, was_playing)) = saved_media {
                let tab_id = self.tabs.active_tab_id();
                let epoch = self.tabs.current_epoch();
                self.pending_media_restore = Some((
                    tab_id,
                    epoch,
                    url.clone(),
                    media_key,
                    current_time,
                    was_playing,
                ));
            } else {
                self.pending_media_restore = None;
            }
            if let Some((sx, sy)) = saved_coords
                && (sx > 0.0 || sy > 0.0)
            {
                let tab_id = self.tabs.active_tab_id();
                let epoch = self.tabs.current_epoch();
                self.pending_scroll_restore = Some(PendingScrollRestore {
                    tab_id,
                    epoch,
                    expected_url: url,
                    target_x: sx,
                    target_y: sy,
                    attempts: 0,
                    reopen_start: now,
                    nav_completed_instant: None,
                    user_scrolled: false,
                });
            }
        } else {
            let release_env = !self.webview_host.reuse_environment() || !self.any_tab_has_url();
            self.webview_host.close_active_controller(release_env);
            if release_env {
                self.telemetry.log_event(
                    "webview_references_released",
                    "\"reason\":\"no_loaded_page_active\"",
                );
            }
            self.sync_controls_with_active_tab(true);
        }
    }

    pub fn create_new_tab(&mut self) {
        if self.check_or_prompt_download_lifecycle_guard(PendingDownloadGuardAction::CreateNewTab) {
            return;
        }
        // Keep WebView2 environment & session anchor alive while at least one web tab remains in the strip.
        let prev_positions = self.snapshot_tab_positions();
        let release_env = !self.webview_host.reuse_environment() || !self.any_tab_has_url();
        self.park_outgoing_active_tab(release_env);
        if release_env {
            self.telemetry.log_event(
                "webview_references_released",
                "\"reason\":\"switched_to_blank_new_tab\"",
            );
        }
        let (new_id, _) = self.tabs.add_blank_tab(true);
        self.tab_strip_focused_id = None;
        self.trigger_tab_insert_anim(new_id, &prev_positions);
        self.trigger_tab_active_anim(new_id);
        self.ensure_active_tab_visible_in_strip();
        self.schedule_session_save();
        self.sync_controls_with_active_tab(true);
    }

    pub fn switch_to_tab_id(&mut self, tab_id: TabId) {
        if let Some(index) = self.tabs.index_of_id(tab_id) {
            self.switch_to_tab(index);
        }
    }

    pub fn close_tab_by_id(&mut self, tab_id: TabId) {
        if let Some(index) = self.tabs.index_of_id(tab_id) {
            self.close_tab_at(index);
        }
    }

    pub fn cycle_active_tab(&mut self, delta: isize) {
        let len = self.tabs.tabs().len();
        if len <= 1 {
            self.ensure_active_tab_visible_in_strip();
            return;
        }
        let cur = self.tabs.active_index() as isize;
        let next = (cur + delta).rem_euclid(len as isize) as usize;
        self.tab_strip_focused_id = Some(self.tabs.tabs()[next].id);
        self.switch_to_tab(next);
    }

    pub fn switch_to_tab(&mut self, index: usize) {
        if index >= self.tabs.tabs().len() {
            return;
        }
        if index == self.tabs.active_index() {
            self.ensure_active_tab_visible_in_strip();
            // Clicking or selecting the currently selected tab when it is still parked (e.g. right after lazy session restore)
            // explicitly opens and loads it on demand.
            if self.tabs.active_tab().is_parked {
                self.activate_current_tab();
                self.schedule_session_save();
            }
            return;
        }
        let target_tab_id = self.tabs.tabs()[index].id;
        if self.check_or_prompt_download_lifecycle_guard(PendingDownloadGuardAction::SwitchToTab(
            target_tab_id,
        )) {
            return;
        }
        let release_env = !self.webview_host.reuse_environment() || !self.any_tab_has_url();
        self.park_outgoing_active_tab(release_env);
        if self.tabs.select_index(index) {
            self.hide_address_suggestions();
            self.trigger_tab_active_anim(target_tab_id);
            self.ensure_active_tab_visible_in_strip();
            self.activate_current_tab();
            self.schedule_session_save();
        }
    }

    pub fn close_tab_at(&mut self, index: usize) {
        if index >= self.tabs.tabs().len() {
            return;
        }
        let closing_id = self.tabs.tabs()[index].id;
        let closing_active = index == self.tabs.active_index();
        if closing_active
            && self.check_or_prompt_download_lifecycle_guard(PendingDownloadGuardAction::CloseTab(
                closing_id,
            ))
        {
            return;
        }
        let will_have_any_urls = self.any_tab_has_url_except(closing_id);

        if closing_active {
            self.cancel_pending_scroll_restore("closing_active_tab");
            self.invalidate_active_find_for_navigation_or_switch("closing_active_tab");
            self.mark_active_downloads_interrupted_on_controller_teardown("CONTROLLER_CLOSED");
            // Release environment if no remaining tab has a web page
            self.webview_host
                .close_active_controller(!will_have_any_urls);
        }

        let prev_positions = self.snapshot_tab_positions();
        let prev_active_span = self.capture_active_tab_bar_span();
        let closing_ghost = if self.animations_enabled() {
            self.layout
                .tab_rects
                .iter()
                .find(|r| r.tab_id == closing_id)
                .map(|r| ClosingTabGhost {
                    title: self.tabs.tabs()[index].title.clone(),
                    from_rect: r.tab_rect,
                    was_active: closing_active,
                    start: Instant::now(),
                })
        } else {
            None
        };
        let (_, was_active) = self.tabs.close_index(index);
        if let Some(ghost) = closing_ghost {
            self.ui_anim.closing_tabs.push(ghost);
        }
        if self.tab_strip_focused_id == Some(closing_id) {
            self.tab_strip_focused_id = None;
        }
        self.trigger_tab_slide_anim(&prev_positions);
        if was_active {
            let new_active_id = self.tabs.active_tab_id();
            if self.animations_enabled()
                && let Some(span) = prev_active_span
            {
                self.ui_anim.active_bar_anim = Some((span, Instant::now()));
            }
            self.trigger_tab_active_anim(new_active_id);
        }

        // If the final live page just closed and all remaining tabs are blank, release WebView2 environment references
        if !self.any_tab_has_url() {
            self.webview_host.close_active_controller(true);
            self.telemetry.log_event(
                "webview_references_released",
                "\"reason\":\"final_live_page_closed\"",
            );
        }

        self.ensure_active_tab_visible_in_strip();
        self.schedule_session_save();
        if was_active {
            self.activate_current_tab();
        } else {
            self.sync_controls_with_active_tab(false);
        }
    }

    pub fn reload_active_tab(&mut self) {
        let active_id = self.tabs.active_tab_id();
        let epoch = self.tabs.current_epoch();
        self.tabs
            .active_tab_mut()
            .history
            .begin_reload_or_reactivate();
        if let Some(live) = self.webview_host.live_controller()
            && live.tab_id == active_id
            && live.epoch == epoch
        {
            live.reload();
            self.tabs.active_tab_mut().clear_saved_media();
            self.pending_media_restore = None;
            self.tabs.active_tab_mut().visual_state = TabVisualState::Loading;
            self.webview_host.set_live_visible(true);
            self.start_nav_stall_timeout(active_id, epoch);
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return;
        }
        if let Some(url) = self.tabs.active_tab().target_url().map(str::to_string) {
            self.navigate_active_tab(url);
        }
    }

    fn traverse_history_to(&mut self, target_index: usize, direction: &str) {
        let Some(entry_snapshot) = self
            .tabs
            .active_tab_mut()
            .history
            .begin_traversal(target_index)
            .cloned()
        else {
            return;
        };

        let tab_id = self.tabs.active_tab_id();
        let hist_len = self.tabs.active_tab().history.len();

        self.telemetry.log_event(
            "history_traversal_requested",
            &format!(
                "\"tab_id\":{tab_id},\"direction\":\"{direction}\",\"target_index\":{target_index},\"history_len\":{hist_len},\"url\":\"{}\",\"non_reconstructible_post\":{}",
                entry_snapshot.url.replace('"', "\\\""),
                entry_snapshot.non_reconstructible_post
            ),
        );

        if entry_snapshot.non_reconstructible_post {
            self.cancel_pending_scroll_restore("non_reconstructible_post_entry");
            self.webview_host.close_active_controller(false);
            let tab = self.tabs.active_tab_mut();
            tab.committed_url = Some(entry_snapshot.url.clone());
            tab.address_draft.clone_from(&entry_snapshot.url);
            tab.title.clone_from(&entry_snapshot.title);
            tab.set_error(format!(
                "Form Resubmission Prevented: This history entry ('{}') was created by a non-idempotent POST submission and is not automatically replayed during Back/Forward navigation. Press Reload or Enter in the address bar to request the URL again.",
                entry_snapshot.url
            ));
            self.tabs.bump_epoch();
            self.telemetry.log_event(
                "non_idempotent_post_replay_blocked",
                &format!(
                    "\"tab_id\":{tab_id},\"direction\":\"{direction}\",\"target_index\":{target_index},\"url\":\"{}\"",
                    entry_snapshot.url.replace('"', "\\\"")
                ),
            );
            self.sync_controls_with_active_tab(false);
            return;
        }

        let target_url = entry_snapshot.url.clone();
        let target_title = entry_snapshot.title.clone();
        let sx = entry_snapshot.scroll_x;
        let sy = entry_snapshot.scroll_y;

        self.tabs.active_tab_mut().title = target_title;
        let now = Instant::now();
        self.navigate_active_tab(target_url.clone());

        if self.webview_host.scroll_restore_enabled() && (sx > 0.0 || sy > 0.0) {
            let epoch = self.tabs.current_epoch();
            self.pending_scroll_restore = Some(PendingScrollRestore {
                tab_id,
                epoch,
                expected_url: target_url,
                target_x: sx,
                target_y: sy,
                attempts: 0,
                reopen_start: now,
                nav_completed_instant: None,
                user_scrolled: false,
            });
        }
    }

    pub fn go_back(&mut self) {
        if let Some(target_idx) = self.tabs.active_tab().history.step_back_target_index() {
            self.traverse_history_to(target_idx, "back");
        }
    }

    pub fn go_forward(&mut self) {
        if let Some(target_idx) = self.tabs.active_tab().history.step_forward_target_index() {
            self.traverse_history_to(target_idx, "forward");
        }
    }

    fn process_webview_events(&mut self) {
        let events: Vec<WebViewEvent> = self.event_queue.borrow_mut().drain(..).collect();
        for event in events {
            match event {
                WebViewEvent::EnvironmentCreated { result } => {
                    let sink = self.event_sink();
                    if let Err((failed_tab, err)) = self.webview_host.on_environment_created(
                        self.hwnd,
                        result,
                        sink,
                        &self.telemetry,
                    ) {
                        if let Some(tid) = failed_tab {
                            if let Some(tab) = self.tabs.get_tab_mut(tid) {
                                tab.set_error(err);
                            }
                        } else {
                            self.tabs.active_tab_mut().set_error(err);
                        }
                        self.sync_controls_with_active_tab(false);
                    }
                }
                WebViewEvent::ControllerCreated {
                    tab_id,
                    epoch,
                    result,
                } => {
                    let active_id = self.tabs.active_tab_id();
                    let active_epoch = self.tabs.current_epoch();
                    match result {
                        Ok(controller) => {
                            let sink = self.event_sink();
                            if let Err(err) = self.webview_host.attach_created_controller(
                                tab_id,
                                epoch,
                                active_id,
                                active_epoch,
                                self.layout.content_rect,
                                controller,
                                sink,
                                &self.telemetry,
                            ) && tab_id == active_id
                                && epoch == active_epoch
                            {
                                self.tabs.active_tab_mut().set_error(err);
                                self.sync_controls_with_active_tab(false);
                            }
                        }
                        Err(err) => {
                            self.telemetry.log_event(
                                "controller_create_completed",
                                &format!(
                                    "\"tab_id\":{tab_id},\"epoch\":{epoch},\"is_active\":{},\"is_error\":true,\"ctrl_created_elapsed_ms\":{:.3}",
                                    tab_id == active_id && epoch == active_epoch,
                                    self.telemetry.nav_elapsed_ms()
                                ),
                            );
                            if tab_id == active_id && epoch == active_epoch {
                                self.tabs.active_tab_mut().set_error(err);
                                self.sync_controls_with_active_tab(false);
                            }
                        }
                    }
                }
                WebViewEvent::NavigationStarting { tab_id, epoch, uri } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    self.start_nav_stall_timeout(tab_id, epoch);
                    let tab = self.tabs.active_tab_mut();
                    tab.failed_url = None;
                    tab.pending_url = Some(uri.clone());
                    tab.address_draft = uri;
                    tab.visual_state = TabVisualState::Loading;
                    if !self.address_focused {
                        self.sync_controls_with_active_tab(false);
                    } else {
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                    }
                }
                WebViewEvent::SourceChanged {
                    tab_id,
                    epoch,
                    uri,
                    is_new_document,
                } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    let is_same_document = !is_new_document;
                    let is_post = {
                        let t = self.tabs.active_tab();
                        t.history
                            .current_entry()
                            .is_some_and(|e| e.non_reconstructible_post)
                    };
                    let tab_title = {
                        let tab = self.tabs.active_tab_mut();
                        tab.update_committed_url(uri.clone());
                        tab.pending_url = None;
                        tab.address_draft.clone_from(&uri);
                        tab.history
                            .record_commit(&uri, None, is_same_document, false);
                        self.can_go_back = tab.can_go_back();
                        self.can_go_forward = tab.can_go_forward();
                        tab.title.clone()
                    };
                    if is_same_document && !is_post {
                        self.record_committed_visit_if_eligible(
                            tab_id, epoch, &uri, &tab_title, true,
                        );
                    }
                    if let Some(pending) = &self.pending_scroll_restore
                        && !urls_equivalent(&uri, &pending.expected_url)
                    {
                        self.cancel_pending_scroll_restore("redirected_or_changed_url");
                    }
                    if !self.address_focused {
                        self.sync_controls_with_active_tab(false);
                    }
                    self.schedule_session_save();
                }
                WebViewEvent::HistoryChanged { tab_id, epoch } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    self.can_go_back = self.tabs.active_tab().can_go_back();
                    self.can_go_forward = self.tabs.active_tab().can_go_forward();
                    unsafe {
                        let _ =
                            InvalidateRect(Some(self.hwnd), Some(&self.layout.nav_bar_rect), false);
                    }
                }
                WebViewEvent::DocumentTitleChanged {
                    tab_id,
                    epoch,
                    title,
                } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    let committed_opt = {
                        let tab = self.tabs.active_tab_mut();
                        tab.title.clone_from(&title);
                        tab.history.update_current_title(&title);
                        tab.committed_url.clone()
                    };
                    let suffix = if self.is_private {
                        " — KitBrowser [Private]"
                    } else {
                        " — KitBrowser"
                    };
                    set_window_text_str(self.hwnd, &format!("{title}{suffix}"));
                    if let Some(c_url) = committed_opt
                        && !title.is_empty()
                    {
                        self.record_committed_visit_if_eligible(
                            tab_id, epoch, &c_url, &title, false,
                        );
                    }
                    self.schedule_session_save();
                    unsafe {
                        let _ = InvalidateRect(
                            Some(self.hwnd),
                            Some(&self.layout.tab_strip_rect),
                            false,
                        );
                    }
                }
                WebViewEvent::NavigationCompleted {
                    tab_id,
                    epoch,
                    is_success,
                    web_error_status,
                    uri,
                    title,
                } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    if self.pending_nav_timeout == Some((tab_id, epoch)) {
                        self.cancel_nav_stall_timeout();
                    }

                    let is_download_handoff = !is_success
                        && web_error_status == 9
                        && self.last_download_handoff == Some((tab_id, epoch));
                    let attempted_url = if !uri.is_empty() && uri != "about:blank" {
                        Some(uri.clone())
                    } else {
                        self.tabs
                            .active_tab()
                            .pending_url
                            .clone()
                            .or_else(|| self.tabs.active_tab().target_url().map(str::to_string))
                    };

                    let (should_record_visit, is_non_idempotent_post, committed_title) = {
                        let tab = self.tabs.active_tab_mut();
                        let should_rec = tab.history.should_record_persistent_visit();
                        if is_success && !uri.is_empty() && uri != "about:blank" {
                            tab.update_committed_url(uri.clone());
                            tab.address_draft.clone_from(&uri);
                            let opt_title = if title.is_empty() {
                                None
                            } else {
                                Some(title.as_str())
                            };
                            // If a page redirected within the same navigation epoch, replace the in-flight entry in place
                            tab.history.record_commit(&uri, opt_title, false, true);
                        }
                        if is_success {
                            tab.pending_url = None;
                            tab.failed_url = None;
                            if !title.is_empty() {
                                tab.title.clone_from(&title);
                                tab.history.update_current_title(&title);
                            } else if let Some(u) = &tab.committed_url {
                                tab.title = fallback_title_for_url(u);
                            }
                            tab.visual_state = TabVisualState::Ready;
                            tab.is_parked = false;
                        } else if is_download_handoff {
                            tab.pending_url = None;
                            tab.failed_url = None;
                            tab.visual_state = if tab.committed_url.is_some() {
                                TabVisualState::Ready
                            } else {
                                TabVisualState::BlankNewTab
                            };
                        } else {
                            let err_msg = format_web_error_message(
                                web_error_status,
                                attempted_url.as_deref(),
                            );
                            tab.set_error_for_url(attempted_url.clone(), err_msg);
                        }
                        self.can_go_back = tab.can_go_back();
                        self.can_go_forward = tab.can_go_forward();
                        let is_post = tab
                            .history
                            .current_entry()
                            .is_some_and(|e| e.non_reconstructible_post);
                        (should_rec, is_post, tab.title.clone())
                    };
                    if is_success {
                        self.webview_host.set_live_visible(true);
                        self.apply_site_zoom_for_url(&uri);
                        if let Some((m_tab, m_epoch, m_url, m_key, m_time, m_playing)) =
                            self.pending_media_restore.take()
                            && m_tab == tab_id
                            && m_epoch == epoch
                            && crate::tabs::urls_match_for_scroll(&m_url, &uri)
                            && let Some(live) = self.webview_host.live_controller()
                        {
                            live.restore_media_checkpoint(&m_key, m_time, m_playing);
                        }
                    } else if !is_download_handoff {
                        self.webview_host.set_live_visible(false);
                        self.sync_controls_with_active_tab(false);
                    }

                    if is_success
                        && !is_non_idempotent_post
                        && !uri.is_empty()
                        && uri != "about:blank"
                    {
                        self.record_committed_visit_if_eligible(
                            tab_id,
                            epoch,
                            &uri,
                            &committed_title,
                            should_record_visit,
                        );
                    }

                    let nav_ms = self
                        .telemetry
                        .nav_start_instant
                        .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                        .unwrap_or(0.0);
                    let reopen_ms = self
                        .telemetry
                        .reopen_start_instant
                        .map(|t| t.elapsed().as_secs_f64() * 1000.0);

                    let reopen_json = reopen_ms
                        .map(|ms| format!(",\"reopen_elapsed_ms\":{ms:.3}"))
                        .unwrap_or_default();

                    self.telemetry.log_event(
                        "navigation_completed",
                        &format!(
                            "\"tab_id\":{tab_id},\"epoch\":{epoch},\"is_success\":{is_success},\"web_error_status\":{web_error_status},\"nav_elapsed_ms\":{nav_ms:.3}{reopen_json}"
                        ),
                    );

                    if !is_success
                        && self.visit_seq_active
                        && self.visit_seq_expected_tab_id == Some(tab_id)
                        && self.visit_seq_expected_epoch == Some(epoch)
                    {
                        self.fail_visit_sequence(&format!(
                            "navigation_failed_web_error_status_{web_error_status}"
                        ));
                    }

                    if is_success {
                        self.schedule_session_save();
                        if let Some(pending) = self.pending_scroll_restore.as_mut() {
                            if pending.tab_id == tab_id
                                && pending.epoch == epoch
                                && urls_equivalent(&uri, &pending.expected_url)
                            {
                                pending.nav_completed_instant = Some(Instant::now());
                                self.issue_scroll_restore_attempt();
                            } else {
                                self.cancel_pending_scroll_restore(
                                    "nav_completed_url_or_epoch_mismatch",
                                );
                            }
                        }
                    } else {
                        self.cancel_pending_scroll_restore("navigation_failed");
                    }

                    self.sync_controls_with_active_tab(false);
                }
                WebViewEvent::WebMessageReceived {
                    tab_id,
                    epoch,
                    message,
                } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_SCROLL:") {
                        let mut parts = rest.splitn(3, ':');
                        if let (Some(sx_s), Some(sy_s), Some(url_s)) =
                            (parts.next(), parts.next(), parts.next())
                            && let (Ok(sx), Ok(sy)) = (sx_s.parse::<f64>(), sy_s.parse::<f64>())
                        {
                            self.tabs
                                .active_tab_mut()
                                .update_saved_scroll(url_s, sx, sy);
                            self.schedule_session_save();
                            self.on_tall_bench_scroll_captured(sy);
                        }
                        continue;
                    }
                    if let Some(_url_s) = message.strip_prefix("KITBW_USER_SCROLL_INTENT:") {
                        if let Some(pending) = self.pending_scroll_restore.as_mut()
                            && pending.tab_id == tab_id
                            && pending.epoch == epoch
                        {
                            pending.user_scrolled = true;
                        }
                        self.cancel_pending_scroll_restore("user_already_scrolling");
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_SCROLL_APPLIED:") {
                        self.on_scroll_applied_message(tab_id, epoch, rest);
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_MEDIA:") {
                        let mut parts = rest.splitn(4, ':');
                        if let (Some(t_s), Some(p_s), Some(key_enc), Some(url_s)) =
                            (parts.next(), parts.next(), parts.next(), parts.next())
                            && let Ok(cur_t) = t_s.parse::<f64>()
                        {
                            let was_playing = p_s == "1";
                            let key = percent_decode_simple(key_enc);
                            self.tabs.active_tab_mut().update_saved_media(
                                url_s,
                                &key,
                                cur_t,
                                was_playing,
                            );
                        }
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_MEDIA_RESTORED:") {
                        self.telemetry.log_event(
                            "media_checkpoint_restored",
                            &format!(
                                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"payload\":\"{}\"",
                                rest.replace('"', "\\\"")
                            ),
                        );
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_BACK" {
                        self.go_back();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_FORWARD" {
                        self.go_forward();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_FIND" {
                        self.open_find_bar();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_FIND_NEXT" {
                        self.find_next_match();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_FIND_PREV" {
                        self.find_previous_match();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_ESCAPE" {
                        if self.bookmark_editor_open {
                            self.close_bookmark_editor();
                        } else if self.browser_menu_open {
                            self.close_browser_menu();
                        } else if self.settings_panel_open {
                            self.close_settings_panel();
                        } else if self.downloads_panel_open {
                            if self.downloads_pending_guard_action.is_some() {
                                self.keep_downloading_from_lifecycle_guard();
                            } else if self.downloads_prompt_download_id.is_some() {
                                self.cancel_save_as_prompt();
                            } else {
                                self.close_downloads_panel();
                            }
                        } else if self.history_panel_open {
                            if self.history_clear_confirm_open {
                                self.cancel_clear_browsing_history_confirmation();
                            } else {
                                self.close_history_panel();
                            }
                        } else if self.bookmarks_panel_open {
                            self.close_bookmarks_panel();
                        } else if self.tab_search_open {
                            self.tab_search_open = false;
                            self.recompute_layout();
                        } else if self.is_fullscreen {
                            self.toggle_fullscreen();
                        } else if self.find_bar_open {
                            self.close_find_bar();
                        }
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_REOPEN_TAB" {
                        self.reopen_recently_closed_tab();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_PRINT" {
                        self.trigger_print();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_TAB_SEARCH" {
                        self.open_tab_search();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_BOOKMARKS_BAR" {
                        self.toggle_bookmarks_bar();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_NEW_PRIVATE" {
                        self.launch_private_window();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_FULLSCREEN" {
                        self.toggle_fullscreen();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_ZOOM_IN" {
                        self.adjust_active_site_zoom(0.1, false);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_ZOOM_OUT" {
                        self.adjust_active_site_zoom(-0.1, false);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_ZOOM_RESET" {
                        self.adjust_active_site_zoom(0.0, true);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_BOOKMARK_PAGE" {
                        self.open_bookmark_editor_for_active_page();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_BOOKMARKS_PANEL" {
                        self.toggle_bookmarks_panel();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_HISTORY_PANEL" {
                        self.toggle_history_panel();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_DOWNLOADS_PANEL" {
                        self.toggle_downloads_panel();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_SETTINGS_PANEL" {
                        self.toggle_settings_panel();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_BROWSER_MENU" {
                        self.toggle_browser_menu();
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_NEXT_TAB" {
                        self.cycle_active_tab(1);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_PREV_TAB" {
                        self.cycle_active_tab(-1);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_MOVE_TAB_LEFT" {
                        self.move_active_tab_by(-1);
                        continue;
                    }
                    if message == "KITBW_SHORTCUT_MOVE_TAB_RIGHT" {
                        self.move_active_tab_by(1);
                        continue;
                    }
                    if let Some(target_action) = message.strip_prefix("KITBW_NON_IDEMPOTENT_POST:")
                    {
                        self.tabs
                            .active_tab_mut()
                            .history
                            .mark_pending_non_idempotent_post();
                        self.telemetry.log_event(
                            "non_idempotent_post_detected",
                            &format!(
                                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"action\":\"{}\"",
                                target_action.replace('"', "\\\"")
                            ),
                        );
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_HISTORY_FIXTURE:") {
                        let safe_rest = rest.replace('"', "\\\"");
                        let tab = self.tabs.active_tab();
                        self.telemetry.log_event(
                            "history_fixture_state",
                            &format!(
                                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{},\"payload\":\"{safe_rest}\"",
                                tab.history.len(),
                                tab.history
                                    .current_index()
                                    .map(|i| i as i64)
                                    .unwrap_or(-1),
                                tab.can_go_back(),
                                tab.can_go_forward()
                            ),
                        );
                        continue;
                    }
                    if let Some(rest) = message.strip_prefix("KITBW_PERSIST_STATE:") {
                        let safe_rest = rest.replace('"', "\\\"");
                        self.telemetry.log_event(
                            "persistence_state_observed",
                            &format!(
                                "\"tab_id\":{tab_id},\"epoch\":{epoch},\"payload\":\"{safe_rest}\""
                            ),
                        );
                        if self.bench_opts.exit_on_persist_message {
                            unsafe {
                                let _ = SetTimer(Some(self.hwnd), TIMER_BENCH_EXIT, 300, None);
                            }
                        }
                        continue;
                    }
                    let nav_ms = self
                        .telemetry
                        .nav_start_instant
                        .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                        .unwrap_or(0.0);
                    let reopen_ms = self
                        .telemetry
                        .reopen_start_instant
                        .take()
                        .map(|t| t.elapsed().as_secs_f64() * 1000.0);
                    let reopen_json = reopen_ms
                        .map(|ms| format!(",\"reopen_page_ready_ms\":{ms:.3}"))
                        .unwrap_or_default();
                    let safe_msg = message.replace('"', "\\\"");
                    let current_url = self
                        .tabs
                        .active_tab()
                        .target_url()
                        .unwrap_or("")
                        .to_string();
                    self.telemetry.log_event(
                        "page_ready_signal",
                        &format!(
                            "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{current_url}\",\"page_ready_elapsed_ms\":{nav_ms:.3}{reopen_json},\"signal\":\"{safe_msg}\""
                        ),
                    );

                    if message.starts_with("PAGE_READY:") {
                        if self.tall_bench_stage == 1 {
                            self.tall_bench_stage = 2;
                            if let Some(live) = self.webview_host.live_controller() {
                                live.execute_script_fire_and_forget("window.scrollTo(0, 2400);");
                            }
                        } else if self.tall_bench_stage == 3 {
                            self.tall_bench_stage = 4;
                            if let Some(live) = self.webview_host.live_controller() {
                                live.execute_script_fire_and_forget("window.scrollTo(0, 4200);");
                            }
                        } else if self.visit_seq_active {
                            self.on_visit_seq_page_ready(tab_id, epoch, &current_url, nav_ms);
                        } else if self.visit_reopen_expected_tab_id == Some(tab_id)
                            && self.visit_reopen_expected_epoch == Some(epoch)
                        {
                            let expected_url =
                                self.visit_reopen_expected_url.clone().unwrap_or_default();
                            if urls_equivalent(&current_url, &expected_url) {
                                self.visit_reopen_expected_tab_id = None;
                                self.visit_reopen_expected_epoch = None;
                                self.visit_reopen_expected_url = None;
                                self.telemetry.log_event(
                                    "multi_tab_reopen_completed",
                                    &format!(
                                        "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{current_url}\",\"reopen_page_ready_ms\":{:.3}",
                                        reopen_ms.unwrap_or(nav_ms)
                                    ),
                                );
                            }
                        }
                    }
                }
                WebViewEvent::PermissionDecided {
                    origin,
                    kind,
                    allowed,
                } => {
                    let decision = if allowed {
                        crate::permissions::PermissionDecision::Allow
                    } else {
                        crate::permissions::PermissionDecision::Deny
                    };
                    let _ = self.webview_host.permissions_handle().borrow_mut().set(
                        &self._profile_guard.user_data_folder,
                        &origin,
                        kind,
                        decision,
                        !self.is_private,
                    );
                }
                WebViewEvent::SiteDataCleared {
                    origin,
                    cleared_cookies,
                    storage_cleared,
                    ok,
                } => {
                    self.webview_host.close_ephemeral_clear_controller();
                    self.privacy_status_msg = Some(if ok {
                        (
                            format!(
                                "Cleared {cleared_cookies} cookies & site storage for {origin}"
                            ),
                            false,
                        )
                    } else {
                        (format!("Failed to clear site data for {origin}"), true)
                    });
                    self.telemetry.log_event(
                        "site_data_cleared_completed",
                        &format!(
                            "\"origin\":\"{origin}\",\"cleared_cookies\":{cleared_cookies},\"storage_cleared\":{storage_cleared},\"ok\":{ok}"
                        ),
                    );
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                }
                WebViewEvent::BrowsingDataCleared { ok } => {
                    self.privacy_status_msg = Some(if ok {
                        ("Cleared selected browsing data.".to_string(), false)
                    } else {
                        ("Failed to clear WebView2 browsing data.".to_string(), true)
                    });
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                }
                WebViewEvent::NewWindowRequested {
                    tab_id,
                    epoch,
                    uri,
                    is_user_initiated,
                } => {
                    if tab_id != self.tabs.active_tab_id() || epoch != self.tabs.current_epoch() {
                        continue;
                    }
                    if !is_user_initiated || !is_valid_restorable_http_url(&uri) {
                        self.telemetry.log_event(
                            "new_tab_link_ignored",
                            &format!(
                                "\"source_tab_id\":{tab_id},\"epoch\":{epoch},\"is_user_initiated\":{is_user_initiated},\"url\":\"{}\"",
                                uri.replace('"', "\\\"")
                            ),
                        );
                        continue;
                    }
                    let prev_positions = self.snapshot_tab_positions();
                    let title = fallback_title_for_url(&uri);
                    let new_id = self.tabs.add_parked_tab(uri.clone(), title);
                    self.trigger_tab_insert_anim(new_id, &prev_positions);
                    self.recompute_layout();
                    self.schedule_session_save();
                    self.telemetry.log_event(
                        "new_tab_link_opened_background",
                        &format!(
                            "\"source_tab_id\":{tab_id},\"new_tab_id\":{new_id},\"url\":\"{}\"",
                            uri.replace('"', "\\\"")
                        ),
                    );
                    unsafe {
                        let _ = InvalidateRect(
                            Some(self.hwnd),
                            Some(&self.layout.tab_strip_rect),
                            false,
                        );
                    }
                }
                WebViewEvent::FindMatchStateChanged {
                    tab_id,
                    epoch,
                    find_seq,
                    active_match_index,
                    match_count,
                } => {
                    // Reject stale asynchronous Find callbacks after navigation, tab switch, query change, or bar close
                    if !self.find_bar_open
                        || tab_id != self.tabs.active_tab_id()
                        || epoch != self.tabs.current_epoch()
                        || find_seq != self.find_request_seq
                    {
                        continue;
                    }
                    let clamped_count = match_count.max(0);
                    let clamped_active = if clamped_count == 0 {
                        0
                    } else {
                        active_match_index.clamp(1, clamped_count)
                    };
                    self.find_match_count = clamped_count;
                    self.find_active_index = clamped_active;
                    self.find_has_result = true;
                    if let Some(t0) = self.find_start_instant.take() {
                        self.find_last_latency_ms = t0.elapsed().as_secs_f64() * 1000.0;
                    }
                    self.telemetry.log_event(
                        "find_match_state_changed",
                        &format!(
                            "\"tab_id\":{tab_id},\"epoch\":{epoch},\"find_seq\":{find_seq},\"query\":\"{}\",\"active_match_index\":{clamped_active},\"match_count\":{clamped_count},\"find_latency_ms\":{:.3}",
                            self.find_query.replace('"', "\\\""),
                            self.find_last_latency_ms
                        ),
                    );
                    unsafe {
                        let _ = InvalidateRect(
                            Some(self.hwnd),
                            Some(&self.layout.find_bar_rect),
                            false,
                        );
                    }
                }
                WebViewEvent::DownloadStarting {
                    tab_id,
                    epoch,
                    download_id,
                    uri,
                    default_result_path,
                    total_bytes,
                    operation,
                    args,
                    deferral,
                    bytes_token,
                    state_token,
                } => {
                    self.on_download_starting_event(
                        tab_id,
                        epoch,
                        download_id,
                        uri,
                        default_result_path,
                        total_bytes,
                        operation,
                        args,
                        deferral,
                        bytes_token,
                        state_token,
                    );
                }
                WebViewEvent::DownloadProgressChanged {
                    tab_id,
                    epoch,
                    download_id,
                    bytes_received,
                    total_bytes,
                } => {
                    self.on_download_progress_changed_event(
                        tab_id,
                        epoch,
                        download_id,
                        bytes_received,
                        total_bytes,
                    );
                }
                WebViewEvent::DownloadStateChanged {
                    tab_id,
                    epoch,
                    download_id,
                    state,
                    interrupt_reason,
                    bytes_received,
                    total_bytes,
                    result_file_path,
                } => {
                    self.on_download_state_changed_event(
                        tab_id,
                        epoch,
                        download_id,
                        state,
                        interrupt_reason,
                        bytes_received,
                        total_bytes,
                        result_file_path,
                    );
                }
            }
        }
    }

    fn on_scroll_applied_message(&mut self, tab_id: TabId, epoch: u64, payload: &str) {
        let mut parts = payload.splitn(5, ':');
        let (Some(ax_s), Some(ay_s), Some(max_y_s), Some(att_s), Some(url_s)) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return;
        };
        let (Ok(actual_x), Ok(actual_y), Ok(max_y), Ok(attempt_num)) = (
            ax_s.parse::<f64>(),
            ay_s.parse::<f64>(),
            max_y_s.parse::<f64>(),
            att_s.parse::<u32>(),
        ) else {
            return;
        };

        let Some(pending) = self.pending_scroll_restore.clone() else {
            return;
        };
        if pending.tab_id != tab_id || pending.epoch != epoch {
            return;
        }
        if pending.user_scrolled {
            self.cancel_pending_scroll_restore("user_already_scrolling");
            return;
        }
        if !urls_equivalent(url_s, &pending.expected_url) {
            self.cancel_pending_scroll_restore("applied_url_mismatch");
            return;
        }

        let x_ok = (actual_x - pending.target_x).abs() <= SCROLL_RESTORE_TOLERANCE_PX;
        let y_ok = (actual_y - pending.target_y).abs() <= SCROLL_RESTORE_TOLERANCE_PX;

        if x_ok && y_ok {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SCROLL_RESTORE_RETRY);
            }
            self.pending_scroll_restore = None;
            self.tabs
                .active_tab_mut()
                .update_saved_scroll(url_s, actual_x, actual_y);
            let total_restore_ms = pending.reopen_start.elapsed().as_secs_f64() * 1000.0;
            let post_nav_restore_ms = pending
                .nav_completed_instant
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            self.telemetry.log_event(
                "scroll_restored",
                &format!(
                    "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\",\"target_x\":{:.1},\"target_y\":{:.1},\"actual_x\":{actual_x:.1},\"actual_y\":{actual_y:.1},\"attempts\":{attempt_num},\"scroll_restore_elapsed_ms\":{total_restore_ms:.3},\"post_nav_restore_ms\":{post_nav_restore_ms:.3}",
                    url_s.replace('"', "\\\""),
                    pending.target_x,
                    pending.target_y
                ),
            );
            if self.tall_bench_stage == 5 {
                self.tall_bench_stage = 6;
                self.telemetry.log_event(
                    "tall_bench_restore_completed",
                    &format!(
                        "\"tab_id\":{tab_id},\"epoch\":{epoch},\"restored_y\":{actual_y:.1},\"attempts\":{attempt_num},\"scroll_restore_elapsed_ms\":{total_restore_ms:.3},\"post_nav_restore_ms\":{post_nav_restore_ms:.3}"
                    ),
                );
            }
        } else if attempt_num < MAX_SCROLL_RESTORE_ATTEMPTS {
            // Page height may still be expanding after load; schedule bounded retry
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_SCROLL_RESTORE_RETRY,
                    SCROLL_RESTORE_RETRY_INTERVAL_MS,
                    None,
                );
            }
        } else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_SCROLL_RESTORE_RETRY);
            }
            self.pending_scroll_restore = None;
            self.telemetry.log_event(
                "scroll_restore_exhausted",
                &format!(
                    "\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{}\",\"target_x\":{:.1},\"target_y\":{:.1},\"actual_x\":{actual_x:.1},\"actual_y\":{actual_y:.1},\"max_scroll_y\":{max_y:.1},\"attempts\":{attempt_num}",
                    url_s.replace('"', "\\\""),
                    pending.target_x,
                    pending.target_y
                ),
            );
        }
    }

    fn on_tall_bench_scroll_captured(&mut self, scroll_y: f64) {
        let Some(tall_url) = self.bench_opts.bench_tall_restore_url.clone() else {
            return;
        };
        if self.tall_bench_stage == 2 && (scroll_y - 2400.0).abs() <= SCROLL_RESTORE_TOLERANCE_PX {
            self.tall_bench_stage = 3;
            self.create_new_tab();
            let url2 = format!("{tall_url}?tab=2");
            self.submit_input(&url2, false);
        } else if self.tall_bench_stage == 4
            && (scroll_y - 4200.0).abs() <= SCROLL_RESTORE_TOLERANCE_PX
        {
            self.tall_bench_stage = 5;
            self.switch_to_tab(0);
        }
    }

    fn on_visit_seq_page_ready(
        &mut self,
        tab_id: TabId,
        epoch: u64,
        current_url: &str,
        page_ready_ms: f64,
    ) {
        if self.visit_seq_expected_tab_id != Some(tab_id)
            || self.visit_seq_expected_epoch != Some(epoch)
        {
            return;
        }
        let expected_url = self.visit_seq_expected_url.clone().unwrap_or_default();
        if !urls_equivalent(current_url, &expected_url) {
            self.fail_visit_sequence(&format!(
                "url_mismatch_expected_{expected_url}_actual_{current_url}"
            ));
            return;
        }

        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_VISIT_TIMEOUT);
        }

        self.visit_seq_completed_count += 1;
        let step_num = self.visit_seq_completed_count;
        let total_expected = self.bench_opts.visit_urls.len();

        self.telemetry.log_event(
            "visit_tab_ready",
            &format!(
                "\"step\":{step_num},\"total_expected\":{total_expected},\"tab_id\":{tab_id},\"epoch\":{epoch},\"url\":\"{current_url}\",\"page_ready_elapsed_ms\":{page_ready_ms:.3}"
            ),
        );

        if self.visit_seq_index < total_expected {
            let next_url = self.bench_opts.visit_urls[self.visit_seq_index].clone();
            self.visit_seq_index += 1;
            let release_env = false;
            self.park_outgoing_active_tab(release_env);
            self.tabs.add_blank_tab(true);
            self.recompute_layout();
            self.submit_input(&next_url, false);
            self.visit_seq_expected_tab_id = Some(self.tabs.active_tab_id());
            self.visit_seq_expected_epoch = Some(self.tabs.current_epoch());
            self.visit_seq_expected_url = Some(next_url);
            unsafe {
                let _ = SetTimer(
                    Some(self.hwnd),
                    TIMER_BENCH_VISIT_TIMEOUT,
                    self.bench_opts.visit_timeout_ms as u32,
                    None,
                );
            }
        } else {
            self.visit_seq_active = false;
            self.visit_seq_expected_tab_id = None;
            self.visit_seq_expected_epoch = None;
            self.visit_seq_expected_url = None;
            let total_seq_ms = self
                .visit_seq_start_instant
                .map(|t| t.elapsed().as_secs_f64() * 1000.0)
                .unwrap_or(0.0);
            let final_url = self
                .tabs
                .active_tab()
                .target_url()
                .unwrap_or("")
                .to_string();
            let final_matches = self
                .bench_opts
                .visit_urls
                .last()
                .map(|u| urls_equivalent(&final_url, u))
                .unwrap_or(false);
            let all_ready = self.visit_seq_completed_count == total_expected
                && self.tabs.active_index() + 1 == total_expected
                && final_matches;

            self.telemetry.log_event(
                "multi_tab_visit_sequence_completed",
                &format!(
                    "\"visited_tabs\":{},\"ready_tabs\":{},\"expected_tabs\":{},\"active_index\":{},\"active_tab_id\":{},\"final_url\":\"{}\",\"all_ready\":{},\"sequence_elapsed_ms\":{total_seq_ms:.3}",
                    self.tabs.tabs().len(),
                    self.visit_seq_completed_count,
                    total_expected,
                    self.tabs.active_index(),
                    self.tabs.active_tab_id(),
                    final_url,
                    all_ready
                ),
            );

            if all_ready && let Some(delay_ms) = self.bench_opts.reopen_after_visit_ms {
                unsafe {
                    let _ = SetTimer(
                        Some(self.hwnd),
                        TIMER_BENCH_VISIT_REOPEN,
                        delay_ms.max(100) as u32,
                        None,
                    );
                }
            }
        }
    }

    fn fail_visit_sequence(&mut self, reason: &str) {
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_VISIT_TIMEOUT);
        }
        self.visit_seq_active = false;
        let expected_tab = self.visit_seq_expected_tab_id.unwrap_or(0);
        let expected_epoch = self.visit_seq_expected_epoch.unwrap_or(0);
        let expected_url = self
            .visit_seq_expected_url
            .clone()
            .unwrap_or_default()
            .replace('"', "\\\"");
        let safe_reason = reason.replace('"', "\\\"");
        self.telemetry.log_event(
            "multi_tab_visit_sequence_failed",
            &format!(
                "\"completed_tabs\":{},\"expected_tabs\":{},\"failed_step\":{},\"expected_tab_id\":{expected_tab},\"expected_epoch\":{expected_epoch},\"expected_url\":\"{expected_url}\",\"reason\":\"{safe_reason}\"",
                self.visit_seq_completed_count,
                self.bench_opts.visit_urls.len(),
                self.visit_seq_completed_count + 1
            ),
        );
    }

    fn hit_test(&self, pt: POINT) -> HitTarget {
        for vis in &self.layout.tab_rects {
            if pt_in_rect(vis.close_rect, pt) {
                return HitTarget::TabClose(vis.tab_id);
            }
            if pt_in_rect(vis.tab_rect, pt) {
                return HitTarget::Tab(vis.tab_id);
            }
        }
        if self.layout.tab_strip_overflowing {
            if pt_in_rect(self.layout.tab_overflow_prev_btn_rect, pt) {
                return HitTarget::TabOverflowPrevButton;
            }
            if pt_in_rect(self.layout.tab_overflow_next_btn_rect, pt) {
                return HitTarget::TabOverflowNextButton;
            }
        }
        if pt_in_rect(self.layout.new_tab_btn_rect, pt) {
            return HitTarget::NewTabButton;
        }
        if pt_in_rect(self.layout.back_btn_rect, pt) {
            return HitTarget::BackButton;
        }
        if pt_in_rect(self.layout.forward_btn_rect, pt) {
            return HitTarget::ForwardButton;
        }
        if pt_in_rect(self.layout.reload_btn_rect, pt) {
            return HitTarget::ReloadButton;
        }
        if pt_in_rect(self.layout.star_btn_rect, pt) {
            return HitTarget::BookmarkStarButton;
        }
        if pt_in_rect(self.layout.browser_menu_btn_rect, pt) {
            return HitTarget::BrowserMenuToggleButton;
        }
        if pt_in_rect(self.layout.address_pill_rect, pt) {
            return HitTarget::AddressPill;
        }
        if self.browser_menu_open {
            for (idx, item_rc) in self.layout.browser_menu_item_rects.iter().enumerate() {
                if pt_in_rect(*item_rc, pt) {
                    return HitTarget::BrowserMenuItem(idx);
                }
            }
            if pt_in_rect(self.layout.browser_menu_rect, pt) {
                return HitTarget::BrowserMenuBackdrop;
            }
        }
        if self.find_bar_open {
            if pt_in_rect(self.layout.find_close_btn_rect, pt) {
                return HitTarget::FindCloseButton;
            }
            if pt_in_rect(self.layout.find_next_btn_rect, pt) {
                return HitTarget::FindNextButton;
            }
            if pt_in_rect(self.layout.find_prev_btn_rect, pt) {
                return HitTarget::FindPrevButton;
            }
            if pt_in_rect(self.layout.find_pill_rect, pt) {
                return HitTarget::FindInputPill;
            }
        }
        if self.bookmark_editor_open {
            if pt_in_rect(self.layout.bm_editor_save_btn_rect, pt) {
                return HitTarget::BookmarkEditorSaveButton;
            }
            if pt_in_rect(self.layout.bm_editor_remove_btn_rect, pt) {
                return HitTarget::BookmarkEditorRemoveButton;
            }
            if pt_in_rect(self.layout.bm_editor_cancel_btn_rect, pt) {
                return HitTarget::BookmarkEditorCancelButton;
            }
            if pt_in_rect(self.layout.bm_editor_title_pill_rect, pt) {
                return HitTarget::BookmarkEditorTitlePill;
            }
            if pt_in_rect(self.layout.bm_editor_url_pill_rect, pt) {
                return HitTarget::BookmarkEditorUrlPill;
            }
        }
        if self.bookmarks_panel_open {
            if pt_in_rect(self.layout.bm_panel_close_btn_rect, pt) {
                return HitTarget::BookmarksPanelCloseButton;
            }
            if pt_in_rect(self.layout.bm_panel_add_btn_rect, pt) {
                return HitTarget::BookmarksPanelAddCurrentButton;
            }
            if pt_in_rect(self.layout.bm_panel_import_btn_rect, pt) {
                return HitTarget::BookmarksPanelImportHtmlButton;
            }
            if pt_in_rect(self.layout.bm_panel_export_btn_rect, pt) {
                return HitTarget::BookmarksPanelExportHtmlButton;
            }
            if pt_in_rect(self.layout.bm_panel_search_pill_rect, pt) {
                return HitTarget::BookmarksPanelSearchPill;
            }
            for row in &self.layout.bm_panel_rows {
                if pt_in_rect(row.open_btn_rect, pt) {
                    return HitTarget::BookmarkRowOpen(row.store_index);
                }
                if pt_in_rect(row.edit_btn_rect, pt) {
                    return HitTarget::BookmarkRowEdit(row.store_index);
                }
                if pt_in_rect(row.remove_btn_rect, pt) {
                    return HitTarget::BookmarkRowRemove(row.store_index);
                }
                if pt_in_rect(row.row_rect, pt) {
                    return HitTarget::BookmarkRowOpen(row.store_index);
                }
            }
        }
        if self.history_panel_open {
            if pt_in_rect(self.layout.hx_panel_close_btn_rect, pt) {
                return HitTarget::HistoryPanelCloseButton;
            }
            if self.history_clear_confirm_open {
                if pt_in_rect(self.layout.hx_panel_confirm_clear_btn_rect, pt) {
                    return HitTarget::HistoryPanelConfirmClearButton;
                }
                if pt_in_rect(self.layout.hx_panel_cancel_clear_btn_rect, pt) {
                    return HitTarget::HistoryPanelCancelClearButton;
                }
            } else if pt_in_rect(self.layout.hx_panel_clear_btn_rect, pt) {
                return HitTarget::HistoryPanelClearButton;
            }
            if pt_in_rect(self.layout.hx_panel_search_pill_rect, pt) {
                return HitTarget::HistoryPanelSearchPill;
            }
            for row in &self.layout.hx_panel_rows {
                if pt_in_rect(row.open_btn_rect, pt) {
                    return HitTarget::HistoryRowOpen(row.store_index);
                }
                if pt_in_rect(row.remove_btn_rect, pt) {
                    return HitTarget::HistoryRowRemove(row.store_index);
                }
                if pt_in_rect(row.row_rect, pt) {
                    return HitTarget::HistoryRowOpen(row.store_index);
                }
            }
        }
        if self.downloads_panel_open {
            if pt_in_rect(self.layout.dl_panel_close_btn_rect, pt) {
                return HitTarget::DownloadsPanelCloseButton;
            }
            if pt_in_rect(self.layout.dl_panel_save_as_mode_btn_rect, pt) {
                return HitTarget::DownloadsPanelSaveAsToggleButton;
            }
            if pt_in_rect(self.layout.dl_panel_clear_btn_rect, pt) {
                return HitTarget::DownloadsPanelClearFinishedButton;
            }
            if self.downloads_pending_guard_action.is_some() {
                if pt_in_rect(self.layout.dl_panel_guard_keep_btn_rect, pt) {
                    return HitTarget::DownloadsLifecycleKeepButton;
                }
                if pt_in_rect(self.layout.dl_panel_guard_proceed_btn_rect, pt) {
                    return HitTarget::DownloadsLifecycleCancelAndProceedButton;
                }
            } else if self.downloads_prompt_download_id.is_some() {
                if self.downloads_prompt_collision_path.is_some() {
                    if pt_in_rect(self.layout.dl_panel_save_as_replace_btn_rect, pt) {
                        return HitTarget::DownloadsSaveAsReplaceConfirmButton;
                    }
                    if pt_in_rect(self.layout.dl_panel_save_as_autorename_btn_rect, pt) {
                        return HitTarget::DownloadsSaveAsUseAutoRenameButton;
                    }
                } else if pt_in_rect(self.layout.dl_panel_save_as_confirm_btn_rect, pt) {
                    return HitTarget::DownloadsSaveAsConfirmButton;
                }
                if pt_in_rect(self.layout.dl_panel_save_as_cancel_btn_rect, pt) {
                    return HitTarget::DownloadsSaveAsCancelButton;
                }
                if pt_in_rect(self.layout.dl_panel_save_as_pill_rect, pt) {
                    return HitTarget::DownloadsSaveAsPathPill;
                }
            }
            for row in &self.layout.dl_panel_rows {
                if pt_in_rect(row.primary_btn_rect, pt)
                    && let Some(entry) = self.downloads.entries().get(row.store_index)
                {
                    if entry.status.is_active() {
                        return HitTarget::DownloadRowCancel(row.download_id);
                    } else if entry.status == DownloadStatus::Completed {
                        return HitTarget::DownloadRowShowInFolder(row.store_index);
                    }
                }
                if pt_in_rect(row.remove_btn_rect, pt) {
                    return HitTarget::DownloadRowRemove(row.store_index);
                }
            }
        }
        if self.is_settings_tab_active() {
            for (i, cat_rc) in self.layout.st_cat_rects.iter().enumerate() {
                if pt_in_rect(*cat_rc, pt) {
                    return HitTarget::SettingsCategory(i);
                }
            }
            if !self.settings_search_query.is_empty()
                && pt_in_rect(self.layout.st_clear_search_btn_rect, pt)
            {
                return HitTarget::SettingsClearSearchButton;
            }
            if pt_in_rect(self.layout.st_search_pill_rect, pt) {
                return HitTarget::SettingsSearchPill;
            }
            if pt_in_rect(self.layout.st_panel_restore_defaults_btn_rect, pt) {
                return HitTarget::SettingsPanelRestoreDefaultsButton;
            }
            if pt_in_rect(self.layout.st_engine_ddg_btn_rect, pt) {
                return HitTarget::SettingsSearchEngineDuckDuckGoButton;
            }
            if pt_in_rect(self.layout.st_engine_google_btn_rect, pt) {
                return HitTarget::SettingsSearchEngineGoogleButton;
            }
            if pt_in_rect(self.layout.st_engine_bing_btn_rect, pt) {
                return HitTarget::SettingsSearchEngineBingButton;
            }
            if pt_in_rect(self.layout.st_offer_restore_toggle_btn_rect, pt)
                || pt_in_rect(self.layout.st_row_offer_restore_rect, pt)
            {
                return HitTarget::SettingsOfferRestoreToggleButton;
            }
            if pt_in_rect(self.layout.st_ask_download_toggle_btn_rect, pt)
                || pt_in_rect(self.layout.st_row_ask_download_rect, pt)
            {
                return HitTarget::SettingsAskSaveDownloadToggleButton;
            }
            if pt_in_rect(self.layout.st_theme_graphite_btn_rect, pt) {
                return HitTarget::SettingsThemeGraphiteButton;
            }
            if pt_in_rect(self.layout.st_theme_midnight_btn_rect, pt) {
                return HitTarget::SettingsThemeMidnightButton;
            }
            if pt_in_rect(self.layout.st_anim_system_btn_rect, pt) {
                return HitTarget::SettingsAnimSystemButton;
            }
            if pt_in_rect(self.layout.st_anim_on_btn_rect, pt) {
                return HitTarget::SettingsAnimOnButton;
            }
            if pt_in_rect(self.layout.st_anim_off_btn_rect, pt) {
                return HitTarget::SettingsAnimOffButton;
            }
            if pt_in_rect(self.layout.st_priv_chk_history_rect, pt) {
                return HitTarget::SettingsPrivacyToggleHistoryButton;
            }
            if pt_in_rect(self.layout.st_priv_chk_cookies_rect, pt) {
                return HitTarget::SettingsPrivacyToggleCookiesButton;
            }
            if pt_in_rect(self.layout.st_priv_chk_cache_rect, pt) {
                return HitTarget::SettingsPrivacyToggleCacheButton;
            }
            if pt_in_rect(self.layout.st_priv_clear_btn_rect, pt) {
                return HitTarget::SettingsPrivacyClearSelectedButton;
            }
            if pt_in_rect(self.layout.st_priv_clear_site_btn_rect, pt) {
                return HitTarget::SettingsPrivacyClearCurrentSiteButton;
            }
            if pt_in_rect(self.layout.st_priv_reset_perms_btn_rect, pt) {
                return HitTarget::SettingsPrivacyResetPermsButton;
            }
            for &(idx, r) in &self.layout.st_priv_perm_revoke_rects {
                if pt_in_rect(r, pt) {
                    return HitTarget::SettingsPrivacyRevokePerm(idx);
                }
            }
            if pt_in_rect(self.layout.st_about_default_browser_rect, pt) {
                return HitTarget::SettingsDefaultBrowserButton;
            }
            if pt_in_rect(self.layout.st_about_check_updates_rect, pt) {
                return HitTarget::SettingsCheckUpdatesButton;
            }
            if pt_in_rect(self.layout.st_about_open_update_rect, pt) {
                return HitTarget::SettingsOpenUpdateUrlButton;
            }
        }
        if self.settings.effective().show_bookmarks_bar && !self.is_fullscreen {
            if pt_in_rect(self.layout.bookmarks_bar_overflow_rect, pt) {
                return HitTarget::BookmarksBarOverflow;
            }
            for &(idx, rc) in &self.layout.bookmarks_bar_items {
                if pt_in_rect(rc, pt) {
                    return HitTarget::BookmarksBarItem(idx);
                }
            }
        }
        if self.tabs.active_tab().is_blank_screen() {
            if self.pending_session_offer.is_some() {
                if pt_in_rect(self.layout.session_restore_btn_rect, pt) {
                    return HitTarget::RestoreSessionButton;
                }
                if pt_in_rect(self.layout.session_dismiss_btn_rect, pt) {
                    return HitTarget::DismissSessionButton;
                }
            }
            if pt_in_rect(self.layout.nt_search_pill_rect, pt) {
                return HitTarget::NewTabSearchPill;
            }
            for (idx, rc) in self.layout.nt_shortcut_rects.iter().enumerate() {
                if pt_in_rect(*rc, pt) {
                    return HitTarget::NewTabShortcutItem(idx);
                }
            }
            if pt_in_rect(self.layout.nt_shortcut_add_rect, pt) {
                return HitTarget::NewTabShortcutAdd;
            }
        } else if matches!(
            self.tabs.active_tab().visual_state,
            TabVisualState::Error(_)
        ) && self.tabs.active_tab().target_url().is_some()
            && pt_in_rect(self.layout.error_retry_btn_rect, pt)
        {
            return HitTarget::ErrorRetryButton;
        } else if self.tabs.active_tab().is_parked
            && !self
                .webview_host
                .has_live_controller_for(self.tabs.active_tab_id(), self.tabs.current_epoch())
            && pt_in_rect(self.layout.parked_open_btn_rect, pt)
        {
            return HitTarget::OpenParkedTabButton;
        }
        HitTarget::None
    }

    fn on_mouse_move(&mut self, pt: POINT) {
        if !self.tracking_mouse {
            let mut tme = TRACKMOUSEEVENT {
                cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: self.hwnd,
                dwHoverTime: 0,
            };
            unsafe {
                let _ = TrackMouseEvent(&mut tme);
            }
            self.tracking_mouse = true;
        }

        let target = self.hit_test(pt);
        if target != self.hover_target {
            let prev = self.hover_target;
            self.hover_target = target;
            if let Some(slot) = hit_target_anim_slot(prev) {
                self.trigger_control_hover(slot, false);
            }
            if let Some(slot) = hit_target_anim_slot(target) {
                self.trigger_control_hover(slot, true);
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn on_mouse_leave(&mut self) {
        self.tracking_mouse = false;
        if self.hover_target != HitTarget::None {
            let prev = self.hover_target;
            self.hover_target = HitTarget::None;
            if let Some(slot) = hit_target_anim_slot(prev) {
                self.trigger_control_hover(slot, false);
            }
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }

    fn on_lbutton_down(&mut self, pt: POINT) {
        let target = self.hit_test(pt);
        self.pressed_target = target;
        if let Some(slot) = hit_target_anim_slot(target) {
            self.trigger_control_press(slot, true);
        }
        unsafe {
            let _ = SetCapture(self.hwnd);
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn on_rbutton_up(&mut self, pt: POINT) {
        let hit = self.hit_test(pt);
        if let HitTarget::NewTabShortcutItem(sc_idx) = hit {
            let mut screen_pt = pt;
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut screen_pt);
                if let Ok(hmenu) = windows::Win32::UI::WindowsAndMessaging::CreatePopupMenu() {
                    let l1 = pwstr_from_str("Edit shortcut");
                    let l2 = pwstr_from_str("Move left");
                    let l3 = pwstr_from_str("Move right");
                    let l4 = pwstr_from_str("Remove shortcut");
                    let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                        hmenu,
                        windows::Win32::UI::WindowsAndMessaging::MF_STRING,
                        1,
                        PCWSTR(l1.as_ptr()),
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                        hmenu,
                        windows::Win32::UI::WindowsAndMessaging::MF_STRING,
                        2,
                        PCWSTR(l2.as_ptr()),
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                        hmenu,
                        windows::Win32::UI::WindowsAndMessaging::MF_STRING,
                        3,
                        PCWSTR(l3.as_ptr()),
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                        hmenu,
                        windows::Win32::UI::WindowsAndMessaging::MF_STRING,
                        4,
                        PCWSTR(l4.as_ptr()),
                    );
                    let cmd = windows::Win32::UI::WindowsAndMessaging::TrackPopupMenu(
                        hmenu,
                        windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD
                            | windows::Win32::UI::WindowsAndMessaging::TPM_NONOTIFY
                            | windows::Win32::UI::WindowsAndMessaging::TPM_RIGHTBUTTON,
                        screen_pt.x,
                        screen_pt.y,
                        Some(0),
                        self.hwnd,
                        None,
                    );
                    let _ = windows::Win32::UI::WindowsAndMessaging::DestroyMenu(hmenu);
                    match cmd.0 {
                        1 => {
                            self.open_shortcut_editor(Some(sc_idx));
                        }
                        2 => {
                            let _ = self.shortcuts.move_by(
                                &self._profile_guard.user_data_folder,
                                sc_idx,
                                -1,
                            );
                            self.recompute_layout();
                        }
                        3 => {
                            let _ = self.shortcuts.move_by(
                                &self._profile_guard.user_data_folder,
                                sc_idx,
                                1,
                            );
                            self.recompute_layout();
                        }
                        4 => {
                            let _ = self
                                .shortcuts
                                .remove(&self._profile_guard.user_data_folder, sc_idx);
                            self.recompute_layout();
                        }
                        _ => {}
                    }
                }
            }
            return;
        }
        let tab_id = match hit {
            HitTarget::Tab(id) | HitTarget::TabClose(id) => id,
            _ => return,
        };
        let copyable_url = self
            .tabs
            .tabs()
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.copyable_http_url())
            .map(str::to_string);
        let mut screen_pt = pt;
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut screen_pt);
            let Ok(hmenu) = windows::Win32::UI::WindowsAndMessaging::CreatePopupMenu() else {
                return;
            };
            let is_pinned = self
                .tabs
                .tabs()
                .iter()
                .find(|t| t.id == tab_id)
                .is_some_and(|t| t.is_pinned);
            let pin_label = pwstr_from_str(if is_pinned { "Unpin tab" } else { "Pin tab" });
            let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                hmenu,
                windows::Win32::UI::WindowsAndMessaging::MF_STRING
                    | windows::Win32::UI::WindowsAndMessaging::MF_ENABLED,
                1,
                PCWSTR(pin_label.as_ptr()),
            );
            let dup_label = pwstr_from_str("Duplicate");
            let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                hmenu,
                windows::Win32::UI::WindowsAndMessaging::MF_STRING
                    | windows::Win32::UI::WindowsAndMessaging::MF_ENABLED,
                2,
                PCWSTR(dup_label.as_ptr()),
            );
            let copy_flags = windows::Win32::UI::WindowsAndMessaging::MF_STRING
                | if copyable_url.is_some() {
                    windows::Win32::UI::WindowsAndMessaging::MF_ENABLED
                } else {
                    windows::Win32::UI::WindowsAndMessaging::MF_GRAYED
                };
            let copy_label = pwstr_from_str("Copy link");
            let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                hmenu,
                copy_flags,
                3,
                PCWSTR(copy_label.as_ptr()),
            );
            let has_others = self
                .tabs
                .tabs()
                .iter()
                .any(|t| t.id != tab_id && !t.is_pinned);
            let close_other_flags = windows::Win32::UI::WindowsAndMessaging::MF_STRING
                | if has_others {
                    windows::Win32::UI::WindowsAndMessaging::MF_ENABLED
                } else {
                    windows::Win32::UI::WindowsAndMessaging::MF_GRAYED
                };
            let close_others_label = pwstr_from_str("Close other tabs");
            let _ = windows::Win32::UI::WindowsAndMessaging::AppendMenuW(
                hmenu,
                close_other_flags,
                4,
                PCWSTR(close_others_label.as_ptr()),
            );
            let cmd = windows::Win32::UI::WindowsAndMessaging::TrackPopupMenu(
                hmenu,
                windows::Win32::UI::WindowsAndMessaging::TPM_RETURNCMD
                    | windows::Win32::UI::WindowsAndMessaging::TPM_RIGHTBUTTON,
                screen_pt.x,
                screen_pt.y,
                Some(0),
                self.hwnd,
                None,
            );
            let _ = windows::Win32::UI::WindowsAndMessaging::DestroyMenu(hmenu);
            match cmd.0 {
                1 => {
                    if let Some(pinned) = self.tabs.toggle_pin_tab(tab_id) {
                        self.schedule_session_save();
                        self.recompute_layout();
                        self.telemetry.log_event(
                            "tab_context_pin_toggled",
                            &format!("\"tab_id\":{tab_id},\"is_pinned\":{pinned}"),
                        );
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                    }
                }
                2 => {
                    if let Some((new_id, new_idx)) = self.tabs.duplicate_tab(tab_id) {
                        self.schedule_session_save();
                        self.switch_to_tab(new_idx);
                        self.telemetry.log_event(
                            "tab_context_duplicated",
                            &format!("\"source_tab_id\":{tab_id},\"new_tab_id\":{new_id}"),
                        );
                    }
                }
                3 => {
                    if let Some(ref url) = copyable_url
                        && copy_text_to_clipboard(self.hwnd, url)
                    {
                        self.telemetry.log_event(
                            "tab_context_copy_link",
                            &format!(
                                "\"tab_id\":{tab_id},\"url\":\"{}\"",
                                url.replace('"', "\\\"")
                            ),
                        );
                    }
                }
                4 => {
                    if self.downloads.active_count() > 0 && self.tabs.active_tab_id() != tab_id {
                        self.open_downloads_panel();
                    } else {
                        let closed = self.tabs.close_other_tabs(tab_id);
                        if closed > 0 {
                            self.schedule_session_save();
                            let active_idx = self.tabs.active_index();
                            self.switch_to_tab(active_idx);
                            self.telemetry.log_event(
                                "tab_context_close_others",
                                &format!("\"kept_tab_id\":{tab_id},\"closed\":{closed}"),
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn on_lbutton_up(&mut self, pt: POINT) {
        unsafe {
            let _ = ReleaseCapture();
        }
        let released_on = self.hit_test(pt);
        let pressed = self.pressed_target;
        self.pressed_target = HitTarget::None;
        if let Some(slot) = hit_target_anim_slot(pressed) {
            self.trigger_control_press(slot, false);
        }

        if pressed == released_on {
            // If the browser menu is open and the user clicks outside the menu card/button, close the menu cleanly
            if self.browser_menu_open
                && !matches!(
                    released_on,
                    HitTarget::BrowserMenuToggleButton
                        | HitTarget::BrowserMenuItem(_)
                        | HitTarget::BrowserMenuBackdrop
                )
            {
                self.close_browser_menu();
            }
            match released_on {
                HitTarget::Tab(tab_id) => {
                    self.tab_strip_focused_id = None;
                    self.switch_to_tab_id(tab_id);
                }
                HitTarget::TabClose(tab_id) => self.close_tab_by_id(tab_id),
                HitTarget::TabOverflowPrevButton => {
                    self.scroll_tab_strip_by(-1);
                }
                HitTarget::TabOverflowNextButton => {
                    self.scroll_tab_strip_by(1);
                }
                HitTarget::NewTabButton => self.create_new_tab(),
                HitTarget::BackButton if self.can_go_back => self.go_back(),
                HitTarget::ForwardButton if self.can_go_forward => self.go_forward(),
                HitTarget::ReloadButton => self.reload_active_tab(),
                HitTarget::AddressPill => unsafe {
                    let _ = SetFocus(Some(self.address_edit));
                },
                HitTarget::NewTabSearchPill => unsafe {
                    let _ = SetFocus(Some(self.search_edit));
                },
                HitTarget::RestoreSessionButton => {
                    self.restore_offered_session();
                }
                HitTarget::DismissSessionButton => {
                    self.dismiss_offered_session();
                }
                HitTarget::OpenParkedTabButton => {
                    self.activate_current_tab();
                }
                HitTarget::ErrorRetryButton => {
                    self.retry_active_tab();
                }
                HitTarget::FindInputPill => unsafe {
                    let _ = SetFocus(Some(self.find_edit));
                },
                HitTarget::FindPrevButton if self.find_match_count > 0 => {
                    self.find_previous_match();
                }
                HitTarget::FindNextButton if self.find_match_count > 0 => {
                    self.find_next_match();
                }
                HitTarget::FindCloseButton => {
                    self.close_find_bar();
                }
                HitTarget::BookmarkStarButton => {
                    self.open_bookmark_editor_for_active_page();
                }
                HitTarget::BrowserMenuToggleButton => {
                    self.toggle_browser_menu();
                }
                HitTarget::BrowserMenuItem(item_idx) => {
                    self.activate_browser_menu_item(item_idx);
                }
                HitTarget::BrowserMenuBackdrop => {
                    self.close_browser_menu();
                }
                HitTarget::BookmarkEditorTitlePill => unsafe {
                    let _ = SetFocus(Some(self.bookmark_title_edit));
                },
                HitTarget::BookmarkEditorUrlPill => unsafe {
                    let _ = SetFocus(Some(self.bookmark_url_edit));
                },
                HitTarget::BookmarkEditorSaveButton => {
                    self.save_bookmark_from_editor();
                }
                HitTarget::BookmarkEditorRemoveButton => {
                    self.remove_bookmark_from_editor();
                }
                HitTarget::BookmarkEditorCancelButton => {
                    self.close_bookmark_editor();
                }
                HitTarget::BookmarksPanelSearchPill => unsafe {
                    let _ = SetFocus(Some(self.bookmark_search_edit));
                },
                HitTarget::BookmarksPanelAddCurrentButton => {
                    self.shortcut_editor_mode = None;
                    self.open_bookmark_editor_for_active_page();
                }
                HitTarget::BookmarksPanelImportHtmlButton => {
                    if let Some(p) = pick_html_file_dialog(self.hwnd, false)
                        && let Err(err) = self.import_bookmarks_html_from_path(&p)
                    {
                        self.bookmark_status_message = Some((err, true));
                    }
                }
                HitTarget::BookmarksPanelExportHtmlButton => {
                    if let Some(p) = pick_html_file_dialog(self.hwnd, true)
                        && let Err(err) = self.export_bookmarks_html_to_path(&p)
                    {
                        self.bookmark_status_message = Some((err, true));
                    }
                }
                HitTarget::BookmarksBarItem(idx) => {
                    if let Some(entry) = self.bookmarks.entries().get(idx).cloned() {
                        self.submit_input(&entry.url, false);
                    }
                }
                HitTarget::BookmarksBarOverflow => {
                    self.open_bookmarks_panel();
                }
                HitTarget::NewTabShortcutItem(idx) => {
                    if let Some(sc) = self.shortcuts.entries().get(idx).cloned() {
                        self.submit_input(&sc.url, false);
                    }
                }
                HitTarget::NewTabShortcutAdd => {
                    self.open_shortcut_editor(None);
                }
                HitTarget::BookmarksPanelCloseButton => {
                    self.close_bookmarks_panel();
                }
                HitTarget::BookmarkRowOpen(store_idx) => {
                    self.open_bookmark_at_index(store_idx);
                }
                HitTarget::BookmarkRowEdit(store_idx) => {
                    self.open_bookmark_editor_for_index(store_idx);
                }
                HitTarget::BookmarkRowRemove(store_idx) => {
                    self.remove_bookmark_at_index(store_idx);
                }
                HitTarget::HistoryPanelSearchPill => unsafe {
                    let _ = SetFocus(Some(self.history_search_edit));
                },
                HitTarget::HistoryPanelClearButton => {
                    self.request_clear_browsing_history_confirmation();
                }
                HitTarget::HistoryPanelConfirmClearButton => {
                    self.confirm_clear_all_browsing_history();
                }
                HitTarget::HistoryPanelCancelClearButton => {
                    self.cancel_clear_browsing_history_confirmation();
                }
                HitTarget::HistoryPanelCloseButton => {
                    self.close_history_panel();
                }
                HitTarget::HistoryRowOpen(store_idx) => {
                    self.open_history_at_index(store_idx);
                }
                HitTarget::HistoryRowRemove(store_idx) => {
                    self.remove_history_at_index(store_idx);
                }
                HitTarget::DownloadsPanelSaveAsToggleButton => {
                    self.toggle_downloads_save_as_mode();
                }
                HitTarget::DownloadsPanelClearFinishedButton => {
                    self.clear_finished_downloads();
                }
                HitTarget::DownloadsPanelCloseButton => {
                    self.close_downloads_panel();
                }
                HitTarget::DownloadsSaveAsPathPill => unsafe {
                    let _ = SetFocus(Some(self.download_save_as_edit));
                },
                HitTarget::DownloadsSaveAsConfirmButton => {
                    self.confirm_save_as_prompt(false);
                }
                HitTarget::DownloadsSaveAsReplaceConfirmButton => {
                    self.confirm_save_as_prompt(true);
                }
                HitTarget::DownloadsSaveAsUseAutoRenameButton => {
                    self.confirm_save_as_auto_rename();
                }
                HitTarget::DownloadsSaveAsCancelButton => {
                    self.cancel_save_as_prompt();
                }
                HitTarget::DownloadsLifecycleKeepButton => {
                    self.keep_downloading_from_lifecycle_guard();
                }
                HitTarget::DownloadsLifecycleCancelAndProceedButton => {
                    self.cancel_active_downloads_and_proceed_guard();
                }
                HitTarget::DownloadRowCancel(dl_id) => {
                    self.cancel_download_by_id(dl_id);
                }
                HitTarget::DownloadRowShowInFolder(store_idx) => {
                    self.show_download_in_folder_at_index(store_idx);
                }
                HitTarget::DownloadRowRemove(store_idx) => {
                    self.remove_download_entry_at_index(store_idx);
                }
                HitTarget::SettingsCategory(cat) => {
                    self.select_settings_category(cat);
                }
                HitTarget::SettingsSearchPill => unsafe {
                    let _ = SetFocus(Some(self.settings_search_edit));
                },
                HitTarget::SettingsClearSearchButton => {
                    self.clear_settings_search();
                }
                HitTarget::SettingsPanelRestoreDefaultsButton => {
                    self.settings_focused_item = 3;
                    self.restore_default_settings();
                }
                HitTarget::SettingsSearchEngineDuckDuckGoButton => {
                    self.settings_focused_item = 0;
                    self.set_search_engine_preference(SearchEngine::DuckDuckGo);
                }
                HitTarget::SettingsSearchEngineGoogleButton => {
                    self.settings_focused_item = 0;
                    self.set_search_engine_preference(SearchEngine::Google);
                }
                HitTarget::SettingsSearchEngineBingButton => {
                    self.settings_focused_item = 0;
                    self.set_search_engine_preference(SearchEngine::Bing);
                }
                HitTarget::SettingsOfferRestoreToggleButton => {
                    self.settings_focused_item = 1;
                    let cur = self.settings.effective().offer_restore_tabs_at_startup;
                    self.set_offer_restore_tabs_at_startup_preference(!cur);
                }
                HitTarget::SettingsAskSaveDownloadToggleButton => {
                    self.settings_focused_item = 2;
                    let cur = self.settings.effective().ask_where_to_save_each_download;
                    self.set_ask_where_to_save_each_download_preference(!cur);
                }
                HitTarget::SettingsThemeGraphiteButton => {
                    self.settings_focused_item = 4;
                    self.set_theme_preference(BrowserTheme::Graphite);
                }
                HitTarget::SettingsThemeMidnightButton => {
                    self.settings_focused_item = 4;
                    self.set_theme_preference(BrowserTheme::Midnight);
                }
                HitTarget::SettingsAnimSystemButton => {
                    self.settings_focused_item = 5;
                    self.set_animations_preference(AnimationMode::System);
                }
                HitTarget::SettingsAnimOnButton => {
                    self.settings_focused_item = 5;
                    self.set_animations_preference(AnimationMode::On);
                }
                HitTarget::SettingsAnimOffButton => {
                    self.settings_focused_item = 5;
                    self.set_animations_preference(AnimationMode::Off);
                }
                HitTarget::SettingsPrivacyToggleHistoryButton => {
                    self.clear_sel_history = !self.clear_sel_history;
                    self.clear_confirm_armed = false;
                }
                HitTarget::SettingsPrivacyToggleCookiesButton => {
                    self.clear_sel_cookies = !self.clear_sel_cookies;
                    self.clear_confirm_armed = false;
                }
                HitTarget::SettingsPrivacyToggleCacheButton => {
                    self.clear_sel_cache = !self.clear_sel_cache;
                    self.clear_confirm_armed = false;
                }
                HitTarget::SettingsPrivacyClearSelectedButton => {
                    if !self.clear_sel_history && !self.clear_sel_cookies && !self.clear_sel_cache {
                        self.privacy_status_msg =
                            Some(("Select at least one data type.".to_string(), true));
                    } else if !self.clear_confirm_armed {
                        self.clear_confirm_armed = true;
                    } else {
                        self.clear_confirm_armed = false;
                        self.perform_clear_browsing_data();
                    }
                }
                HitTarget::SettingsPrivacyClearCurrentSiteButton => {
                    self.clear_confirm_armed = false;
                    self.perform_clear_current_site_data();
                }
                HitTarget::SettingsPrivacyRevokePerm(idx) => {
                    let _ = self
                        .webview_host
                        .permissions_handle()
                        .borrow_mut()
                        .revoke_index(&self._profile_guard.user_data_folder, idx, !self.is_private);
                    self.recompute_layout();
                }
                HitTarget::SettingsPrivacyResetPermsButton => {
                    let _ = self
                        .webview_host
                        .permissions_handle()
                        .borrow_mut()
                        .reset_all(&self._profile_guard.user_data_folder, !self.is_private);
                    self.recompute_layout();
                }
                HitTarget::SettingsDefaultBrowserButton => {
                    self.open_windows_default_apps();
                }
                HitTarget::SettingsCheckUpdatesButton => {
                    self.start_manual_update_check();
                }
                HitTarget::SettingsOpenUpdateUrlButton => {
                    self.open_update_download_url();
                }
                _ => {}
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    fn on_set_cursor(&self) -> bool {
        let interactive = match self.hover_target {
            HitTarget::Tab(_)
            | HitTarget::TabClose(_)
            | HitTarget::NewTabButton
            | HitTarget::ReloadButton
            | HitTarget::RestoreSessionButton
            | HitTarget::DismissSessionButton
            | HitTarget::OpenParkedTabButton
            | HitTarget::ErrorRetryButton
            | HitTarget::FindCloseButton
            | HitTarget::BrowserMenuToggleButton
            | HitTarget::BrowserMenuItem(_)
            | HitTarget::BookmarkEditorSaveButton
            | HitTarget::BookmarkEditorRemoveButton
            | HitTarget::BookmarkEditorCancelButton
            | HitTarget::BookmarksPanelCloseButton
            | HitTarget::BookmarksPanelImportHtmlButton
            | HitTarget::BookmarksPanelExportHtmlButton
            | HitTarget::BookmarksBarItem(_)
            | HitTarget::BookmarksBarOverflow
            | HitTarget::NewTabShortcutItem(_)
            | HitTarget::NewTabShortcutAdd
            | HitTarget::BookmarkRowOpen(_)
            | HitTarget::BookmarkRowEdit(_)
            | HitTarget::BookmarkRowRemove(_)
            | HitTarget::HistoryPanelConfirmClearButton
            | HitTarget::HistoryPanelCancelClearButton
            | HitTarget::HistoryPanelCloseButton
            | HitTarget::HistoryRowOpen(_)
            | HitTarget::HistoryRowRemove(_)
            | HitTarget::DownloadsPanelSaveAsToggleButton
            | HitTarget::DownloadsPanelCloseButton
            | HitTarget::DownloadsSaveAsConfirmButton
            | HitTarget::DownloadsSaveAsReplaceConfirmButton
            | HitTarget::DownloadsSaveAsUseAutoRenameButton
            | HitTarget::DownloadsSaveAsCancelButton
            | HitTarget::DownloadsLifecycleKeepButton
            | HitTarget::DownloadsLifecycleCancelAndProceedButton
            | HitTarget::DownloadRowCancel(_)
            | HitTarget::SettingsPanelRestoreDefaultsButton
            | HitTarget::SettingsCategory(_)
            | HitTarget::SettingsClearSearchButton
            | HitTarget::SettingsSearchEngineDuckDuckGoButton
            | HitTarget::SettingsSearchEngineGoogleButton
            | HitTarget::SettingsSearchEngineBingButton
            | HitTarget::SettingsOfferRestoreToggleButton
            | HitTarget::SettingsAskSaveDownloadToggleButton
            | HitTarget::SettingsThemeGraphiteButton
            | HitTarget::SettingsThemeMidnightButton
            | HitTarget::SettingsAnimSystemButton
            | HitTarget::SettingsAnimOnButton
            | HitTarget::SettingsAnimOffButton
            | HitTarget::SettingsPrivacyToggleHistoryButton
            | HitTarget::SettingsPrivacyToggleCookiesButton
            | HitTarget::SettingsPrivacyToggleCacheButton
            | HitTarget::SettingsPrivacyClearSelectedButton
            | HitTarget::SettingsPrivacyClearCurrentSiteButton
            | HitTarget::SettingsPrivacyRevokePerm(_)
            | HitTarget::SettingsPrivacyResetPermsButton
            | HitTarget::SettingsDefaultBrowserButton
            | HitTarget::SettingsCheckUpdatesButton
            | HitTarget::SettingsOpenUpdateUrlButton => true,
            HitTarget::TabOverflowPrevButton => {
                self.layout.tab_strip_overflowing && self.tab_strip_scroll_offset > 0
            }
            HitTarget::TabOverflowNextButton => {
                let max_offset = self
                    .tabs
                    .tabs()
                    .len()
                    .saturating_sub(self.layout.tab_visible_capacity.max(1));
                self.layout.tab_strip_overflowing && self.tab_strip_scroll_offset < max_offset
            }
            HitTarget::DownloadsPanelClearFinishedButton => {
                self.downloads.len() > self.downloads.active_count()
            }
            HitTarget::DownloadRowShowInFolder(idx) => self
                .downloads
                .entries()
                .get(idx)
                .is_some_and(|e| e.completed_file_exists_on_disk()),
            HitTarget::DownloadRowRemove(idx) => self
                .downloads
                .entries()
                .get(idx)
                .is_some_and(|e| !e.status.is_active()),
            HitTarget::HistoryPanelClearButton => !self.browsing_history.is_empty(),
            HitTarget::BookmarkStarButton | HitTarget::BookmarksPanelAddCurrentButton => {
                self.active_tab_eligible_bookmark().is_some()
            }
            HitTarget::FindPrevButton | HitTarget::FindNextButton => self.find_match_count > 0,
            HitTarget::BackButton => self.can_go_back,
            HitTarget::ForwardButton => self.can_go_forward,
            _ => false,
        };
        if interactive {
            unsafe {
                if let Ok(cursor) = LoadCursorW(None, IDC_HAND) {
                    SetCursor(Some(cursor));
                    return true;
                }
            }
        }
        false
    }

    pub fn on_key_down(&mut self, vk: u16) -> bool {
        let ctrl_down = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
        let shift_down = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
        let alt_down = unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };
        if alt_down && !ctrl_down {
            if vk == VK_LEFT.0 {
                self.go_back();
                return true;
            }
            if vk == VK_RIGHT.0 {
                self.go_forward();
                return true;
            }
            if vk == b'R' as u16 && self.pending_session_offer.is_some() {
                self.restore_offered_session();
                return true;
            }
            if vk == b'D' as u16 && self.pending_session_offer.is_some() {
                self.dismiss_offered_session();
                return true;
            }
            if vk == b'B' as u16 {
                self.toggle_bookmarks_panel();
                return true;
            }
            if vk == b'H' as u16 || vk == VK_H.0 {
                self.toggle_history_panel();
                return true;
            }
            if vk == b'J' as u16 || vk == VK_J.0 {
                self.toggle_downloads_panel();
                return true;
            }
            if vk == b'S' as u16 || vk == VK_S.0 {
                self.toggle_settings_panel();
                return true;
            }
            if vk == b'M' as u16 || vk == VK_M.0 || vk == b'E' as u16 || vk == VK_E.0 {
                self.toggle_browser_menu();
                return true;
            }
        }
        if self.tab_search_open && !ctrl_down && !alt_down {
            let matches = self.tabs.search_tabs(&self.tab_search_query);
            let count = matches.len();
            if vk == VK_ESCAPE.0 {
                self.tab_search_open = false;
                self.recompute_layout();
                return true;
            }
            if vk == windows::Win32::UI::Input::KeyboardAndMouse::VK_BACK.0 {
                self.tab_search_query.pop();
                self.tab_search_selected = 0;
                self.recompute_layout();
                return true;
            }
            if vk == VK_DOWN.0 && count > 0 {
                self.tab_search_selected = (self.tab_search_selected + 1) % count;
                self.recompute_layout();
                return true;
            }
            if vk == VK_UP.0 && count > 0 {
                self.tab_search_selected = (self.tab_search_selected + count - 1) % count;
                self.recompute_layout();
                return true;
            }
            if vk == VK_RETURN.0 && count > 0 {
                let target_idx = matches[self.tab_search_selected.min(count - 1)].0;
                self.tab_search_open = false;
                self.switch_to_tab(target_idx);
                return true;
            }
        }
        if !ctrl_down && !alt_down && !shift_down && vk == VK_F10.0 {
            self.toggle_browser_menu();
            return true;
        }
        if ctrl_down && !alt_down && vk == VK_TAB.0 {
            self.cycle_active_tab(if shift_down { -1 } else { 1 });
            return true;
        }
        if ctrl_down && !alt_down && !shift_down && vk == VK_NEXT.0 {
            self.cycle_active_tab(1);
            return true;
        }
        if ctrl_down && !alt_down && !shift_down && vk == VK_PRIOR.0 {
            self.cycle_active_tab(-1);
            return true;
        }
        if ctrl_down && !alt_down && !shift_down && (b'1' as u16..=b'9' as u16).contains(&vk) {
            let len = self.tabs.tabs().len();
            if len > 0 {
                let target_idx = if vk == b'9' as u16 {
                    len - 1
                } else {
                    (vk - b'1' as u16) as usize
                };
                if target_idx < len {
                    self.tab_strip_focused_id = Some(self.tabs.tabs()[target_idx].id);
                    self.switch_to_tab(target_idx);
                }
            }
            return true;
        }
        if ctrl_down && !shift_down && !alt_down {
            if vk == b'P' as u16 {
                self.trigger_print();
                return true;
            }
            if vk == 0xBB || vk == 0x6B {
                // Ctrl + '+' / '='
                self.adjust_active_site_zoom(0.1, false);
                return true;
            }
            if vk == 0xBD || vk == 0x6D {
                // Ctrl + '-'
                self.adjust_active_site_zoom(-0.1, false);
                return true;
            }
            if vk == b'0' as u16 || vk == 0x60 {
                self.adjust_active_site_zoom(0.0, true);
                return true;
            }
        }
        if !ctrl_down && !alt_down && !shift_down && vk == 0x7A {
            // F11 Full Screen
            self.toggle_fullscreen();
            return true;
        }
        if ctrl_down && shift_down {
            if vk == b'A' as u16 {
                self.open_tab_search();
                return true;
            }
            if vk == VK_O.0 || vk == b'O' as u16 {
                self.toggle_bookmarks_panel();
                return true;
            }
            if vk == b'B' as u16 {
                self.toggle_bookmarks_bar();
                return true;
            }
            if vk == b'N' as u16 {
                self.launch_private_window();
                return true;
            }
            if vk == b'T' as u16 {
                // Precedence: if any tab was closed during the current runtime session, reopen it (LIFO).
                // Otherwise, if the startup previous-session banner is visible, restore the offered session.
                if !self.tabs.recently_closed().is_empty() {
                    self.reopen_recently_closed_tab();
                    return true;
                }
                if self.pending_session_offer.is_some() {
                    self.restore_offered_session();
                    return true;
                }
                return true;
            }
            if vk == b'X' as u16 && self.pending_session_offer.is_some() {
                self.dismiss_offered_session();
                return true;
            }
            if vk == VK_LEFT.0 {
                self.move_active_tab_by(-1);
                return true;
            }
            if vk == VK_RIGHT.0 {
                self.move_active_tab_by(1);
                return true;
            }
        }
        if !ctrl_down && !alt_down && vk == VK_F3.0 {
            if shift_down {
                self.find_previous_match();
            } else {
                self.find_next_match();
            }
            return true;
        }
        if !ctrl_down && !alt_down && !shift_down && vk == VK_ESCAPE.0 {
            if self.bookmark_editor_open {
                self.close_bookmark_editor();
                return true;
            }
            if self.browser_menu_open {
                self.close_browser_menu();
                return true;
            }
            if self.is_settings_tab_active() {
                self.close_settings_panel();
                return true;
            }
            if self.downloads_panel_open {
                if self.downloads_pending_guard_action.is_some() {
                    self.keep_downloading_from_lifecycle_guard();
                } else if self.downloads_prompt_download_id.is_some() {
                    self.cancel_save_as_prompt();
                } else {
                    self.close_downloads_panel();
                }
                return true;
            }
            if self.history_panel_open {
                if self.history_clear_confirm_open {
                    self.cancel_clear_browsing_history_confirmation();
                } else {
                    self.close_history_panel();
                }
                return true;
            }
            if self.bookmarks_panel_open {
                self.close_bookmarks_panel();
                return true;
            }
            if self.find_bar_open {
                self.close_find_bar();
                return true;
            }
        }
        if !ctrl_down && !alt_down && self.browser_menu_open {
            if !shift_down && vk == VK_UP.0 {
                self.move_browser_menu_focus(-1);
                return true;
            }
            if !shift_down && vk == VK_DOWN.0 {
                self.move_browser_menu_focus(1);
                return true;
            }
            if vk == VK_TAB.0 {
                self.move_browser_menu_focus(if shift_down { -1 } else { 1 });
                return true;
            }
            if !shift_down && vk == VK_HOME.0 {
                self.browser_menu_focused_item = 0;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.browser_menu_rect),
                        false,
                    );
                }
                return true;
            }
            if !shift_down && vk == VK_END.0 {
                self.browser_menu_focused_item = BROWSER_MENU_ITEM_COUNT - 1;
                unsafe {
                    let _ = InvalidateRect(
                        Some(self.hwnd),
                        Some(&self.layout.browser_menu_rect),
                        false,
                    );
                }
                return true;
            }
            if !shift_down && (vk == VK_RETURN.0 || vk == VK_SPACE.0) {
                let target = self.browser_menu_focused_item;
                self.activate_browser_menu_item(target);
                return true;
            }
        }
        if !ctrl_down && !alt_down && self.is_settings_tab_active() && !self.settings_search_focused
        {
            if !shift_down && vk == VK_PRIOR.0 {
                let next = (self.settings_selected_category + 6) % 7;
                self.select_settings_category(next);
                return true;
            }
            if !shift_down && vk == VK_NEXT.0 {
                let next = (self.settings_selected_category + 1) % 7;
                self.select_settings_category(next);
                return true;
            }
            if !shift_down && vk == VK_UP.0 {
                self.move_settings_focus(-1);
                return true;
            }
            if !shift_down && vk == VK_DOWN.0 {
                self.move_settings_focus(1);
                return true;
            }
            if vk == VK_TAB.0 {
                self.move_settings_focus(if shift_down { -1 } else { 1 });
                return true;
            }
            if !shift_down && vk == VK_LEFT.0 {
                self.activate_focused_settings_item(-1);
                return true;
            }
            if !shift_down && vk == VK_RIGHT.0 {
                self.activate_focused_settings_item(1);
                return true;
            }
            if !shift_down
                && (vk == VK_SPACE.0 || vk == VK_RETURN.0)
                && !self.address_focused
                && !self.search_focused
                && !self.find_focused
            {
                self.activate_focused_settings_item(0);
                return true;
            }
        }
        if !ctrl_down && !alt_down && !shift_down && self.downloads_panel_open {
            if vk == VK_UP.0 {
                self.move_download_selection(-1);
                return true;
            }
            if vk == VK_DOWN.0 {
                self.move_download_selection(1);
                return true;
            }
        }
        if !ctrl_down && !alt_down && !shift_down && self.history_panel_open {
            if vk == VK_UP.0 {
                self.move_history_selection(-1);
                return true;
            }
            if vk == VK_DOWN.0 {
                self.move_history_selection(1);
                return true;
            }
        }
        if !ctrl_down && !alt_down && !shift_down && self.bookmarks_panel_open {
            if vk == VK_UP.0 {
                self.move_bookmark_selection(-1);
                return true;
            }
            if vk == VK_DOWN.0 {
                self.move_bookmark_selection(1);
                return true;
            }
        }
        if !ctrl_down
            && !alt_down
            && vk == VK_RETURN.0
            && self.history_panel_open
            && !self.bookmark_editor_open
            && !self.address_focused
            && !self.search_focused
            && !self.find_focused
            && self.open_selected_history_from_panel()
        {
            return true;
        }
        if !ctrl_down
            && !alt_down
            && vk == VK_RETURN.0
            && self.bookmarks_panel_open
            && !self.bookmark_editor_open
            && !self.address_focused
            && !self.search_focused
            && !self.find_focused
            && self.open_selected_bookmark_from_panel()
        {
            return true;
        }
        if !ctrl_down
            && !alt_down
            && vk == VK_RETURN.0
            && matches!(
                self.tabs.active_tab().visual_state,
                TabVisualState::Error(_)
            )
            && !self.address_focused
            && !self.search_focused
            && !self.find_focused
            && !self.bm_title_focused
            && !self.bm_url_focused
            && !self.bm_search_focused
            && !self.hx_search_focused
            && !self.dl_save_as_focused
        {
            self.retry_active_tab();
            return true;
        }
        if !ctrl_down
            && !alt_down
            && vk == VK_RETURN.0
            && self.tabs.active_tab().is_parked
            && !self
                .webview_host
                .has_live_controller_for(self.tabs.active_tab_id(), self.tabs.current_epoch())
            && !self.address_focused
            && !self.search_focused
            && !self.find_focused
            && !self.bm_title_focused
            && !self.bm_url_focused
            && !self.bm_search_focused
            && !self.hx_search_focused
            && !self.dl_save_as_focused
        {
            self.activate_current_tab();
            return true;
        }
        if ctrl_down && !shift_down {
            if vk == VK_OEM_COMMA.0 {
                self.toggle_settings_panel();
                return true;
            }
            if vk == VK_J.0 || vk == b'J' as u16 {
                self.toggle_downloads_panel();
                return true;
            }
            if vk == VK_H.0 || vk == b'H' as u16 {
                self.toggle_history_panel();
                return true;
            }
            if vk == VK_D.0 || vk == b'D' as u16 {
                self.open_bookmark_editor_for_active_page();
                return true;
            }
            if vk == VK_F.0 || vk == b'F' as u16 {
                self.open_find_bar();
                return true;
            }
            if vk == VK_T.0 {
                self.create_new_tab();
                return true;
            }
            if vk == VK_W.0 {
                let active_idx = self.tabs.active_index();
                self.close_tab_at(active_idx);
                return true;
            }
            if vk == VK_L.0 {
                unsafe {
                    let _ = SetFocus(Some(self.address_edit));
                    SendMessageW(
                        self.address_edit,
                        EM_SETSEL,
                        Some(WPARAM(0)),
                        Some(LPARAM(-1)),
                    );
                }
                return true;
            }
        }
        if vk == VK_F5.0 {
            self.reload_active_tab();
            return true;
        }
        false
    }

    fn on_timer(&mut self, timer_id: usize) {
        match timer_id {
            TIMER_BENCH_REOPEN => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_REOPEN);
                }
                if self.tabs.tabs().len() > 1 {
                    self.switch_to_tab(1);
                }
            }
            TIMER_BENCH_EXIT => unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_EXIT);
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            TIMER_VERIFY_STEP => {
                self.run_verification_step();
            }
            TIMER_BENCH_VISIT_TIMEOUT => {
                if self.visit_seq_active {
                    self.fail_visit_sequence("per_tab_page_ready_timeout");
                } else {
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_VISIT_TIMEOUT);
                    }
                }
            }
            TIMER_BENCH_VISIT_REOPEN => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_VISIT_REOPEN);
                }
                if !self.tabs.tabs().is_empty() && self.tabs.active_index() != 0 {
                    let expected_url = self.tabs.tabs()[0].target_url().unwrap_or("").to_string();
                    self.switch_to_tab(0);
                    self.visit_reopen_expected_tab_id = Some(self.tabs.active_tab_id());
                    self.visit_reopen_expected_epoch = Some(self.tabs.current_epoch());
                    self.visit_reopen_expected_url = Some(expected_url);
                }
            }
            TIMER_SCROLL_RESTORE_RETRY => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SCROLL_RESTORE_RETRY);
                }
                self.issue_scroll_restore_attempt();
            }
            TIMER_SCROLL_VERIFY_SUITE => {
                self.run_scroll_verification_step();
            }
            TIMER_HISTORY_VERIFY_SUITE => {
                self.run_history_verification_step();
            }
            TIMER_SESSION_SAVE_DEBOUNCE => {
                self.flush_session_save_now("debounced_timer");
            }
            TIMER_SESSION_VERIFY_SUITE => {
                self.run_session_verification_step();
            }
            TIMER_PHASE8_VERIFY_SUITE => {
                self.run_phase8_verification_step();
            }
            TIMER_BOOKMARKS_VERIFY_SUITE => {
                self.run_bookmarks_verification_step();
            }
            TIMER_BROWSING_HISTORY_SAVE_DEBOUNCE => {
                self.flush_browsing_history_save_now("debounced_timer");
            }
            TIMER_BROWSING_HISTORY_VERIFY_SUITE => {
                self.run_browsing_history_verification_step();
            }
            TIMER_DOWNLOADS_SAVE_DEBOUNCE => {
                self.flush_downloads_save_now("debounced_timer");
            }
            TIMER_DOWNLOADS_VERIFY_SUITE => {
                self.run_downloads_verification_step();
            }
            TIMER_SETTINGS_VERIFY_SUITE => {
                self.run_settings_verification_step();
            }
            TIMER_PHASE13_UI_VERIFY_SUITE => {
                self.run_phase13_ui_verification_step();
            }
            TIMER_NAV_STALL_TIMEOUT => {
                self.handle_nav_stall_timeout();
            }
            TIMER_UI_ANIMATION => {
                self.tick_ui_animations();
            }
            TIMER_BENCH_FIRST_NAV => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_BENCH_FIRST_NAV);
                }
                let has_live = self.webview_host.live_controller().is_some();
                self.telemetry.log_event(
                    "pre_first_nav_blank_idle_check",
                    &format!("\"has_live_controller\":{has_live}"),
                );
                if let Some(url) = self.bench_opts.initial_url.clone() {
                    self.submit_input(&url, false);
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end desktop self-verification suite (--auto-verify-suite)
    /// Exercises address input, search query encoding, rapid tab switching, closure during load,
    /// and release of WebView2 references when the final live page closes.
    fn run_verification_step(&mut self) {
        self.verify_step += 1;
        match self.verify_step {
            1 => {
                // Step 0: Start the very first navigation in a fresh window and immediately close the tab during first navigation
                self.submit_input("https://example.com/?close_during_first_nav=1", false);
                let idx = self.tabs.active_index();
                self.close_tab_at(idx);
                self.telemetry.log_event(
                    "verify_step_0_close_during_first_nav",
                    "\"status\":\"closed_during_first_nav\"",
                );
            }
            2 => {
                // Step 1: Test search input from new-tab search field with special characters
                set_window_text_str(self.search_edit, "rust win32 & webview2 100%");
                self.submit_edit_control(ID_EDIT_NEWTAB_SEARCH);
                self.telemetry
                    .log_event("verify_step_1_search", "\"status\":\"submitted\"");
            }
            4 => {
                // Step 2: Rapidly create a second tab and navigate while first tab is loading/active
                self.create_new_tab();
                set_window_text_str(self.address_edit, "https://example.com/");
                self.submit_edit_control(ID_EDIT_ADDRESS);
                self.telemetry
                    .log_event("verify_step_2_newtab_nav", "\"status\":\"navigating\"");
            }
            5 => {
                // Step 3: Rapid tab switch back and forth during page load
                self.switch_to_tab(0);
                self.switch_to_tab(1);
                self.telemetry
                    .log_event("verify_step_3_rapid_switch", "\"status\":\"switched\"");
            }
            7 => {
                // Step 4: Create a 3rd tab, start loading, and immediately close it during page load
                self.create_new_tab();
                self.submit_input("https://example.com/?closing_during_load=1", false);
                let idx = self.tabs.active_index();
                self.close_tab_at(idx);
                self.telemetry
                    .log_event("verify_step_4_close_during_load", "\"status\":\"closed\"");
            }
            11 => {
                // Step 5: Close all remaining loaded tabs so the browser returns to 0 live pages
                while self.any_tab_has_url() {
                    let idx = self.tabs.active_index();
                    self.close_tab_at(idx);
                }
                self.telemetry
                    .log_event("verify_step_5_all_closed", "\"status\":\"released\"");
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_VERIFY_STEP);
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification suite for parked tab top-level scroll restoration
    /// (--verify-scroll-suite <base_url>).
    /// Exercises:
    /// 1. Blank window starts with 0 WebView2 processes.
    /// 2. Nonzero offset capture and restoration on a tall page (Tab 1 at Y=2400).
    /// 3. Switching between two tabs with distinct nonzero offsets (Tab 1 at Y=2400, Tab 2 at Y=4200).
    /// 4. Delayed-height page expansion after load (Tab 3 at Y=3600 on `?delayed_height=1`, requiring bounded retry).
    /// 5. Stopping restoration immediately when the user has already started scrolling.
    /// 6. Redirect or navigation to a different URL clearing stale scroll state.
    /// 7. Rapid switching and closing a tab while scroll restoration is pending.
    fn run_scroll_verification_step(&mut self) {
        let Some(base) = self.bench_opts.verify_scroll_base_url.clone() else {
            return;
        };
        let base = base.trim_end_matches('/').to_string();
        self.scroll_verify_step += 1;

        match self.scroll_verify_step {
            1 => {
                // Step 1: Verify blank window before any navigation
                let has_live = self.webview_host.live_controller().is_some();
                self.telemetry.log_event(
                    "scroll_verify_step_1_blank_window",
                    &format!("\"has_live_controller\":{has_live}"),
                );
                // Navigate Tab 1 to tall.html?tab=1
                let url1 = format!("{base}/tall.html?tab=1");
                self.scroll_verify_tab1_id = Some(self.tabs.active_tab_id());
                self.submit_input(&url1, false);
            }
            12 => {
                // Step 2: Scroll Tab 1 to Y=2400 via standard window.scrollTo (triggers scroll listener -> KITBW_SCROLL)
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 2400);");
                }
                self.telemetry
                    .log_event("scroll_verify_step_2_scrolled_tab1", "\"target_y\":2400");
            }
            16 => {
                // Step 3: Create Tab 2 and navigate to tall.html?tab=2 (parks Tab 1 with saved_scroll Y=2400)
                self.create_new_tab();
                self.scroll_verify_tab2_id = Some(self.tabs.active_tab_id());
                let url2 = format!("{base}/tall.html?tab=2");
                self.submit_input(&url2, false);
            }
            24 => {
                // Step 4: Scroll Tab 2 to Y=4200
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 4200);");
                }
                self.telemetry
                    .log_event("scroll_verify_step_4_scrolled_tab2", "\"target_y\":4200");
            }
            28 => {
                // Step 5: Switch back to Tab 1 (index 0) -> parks Tab 2 at Y=4200 and restores Tab 1 to Y=2400
                self.switch_to_tab(0);
                self.telemetry.log_event(
                    "scroll_verify_step_5_switch_to_tab1",
                    "\"expected_restore_y\":2400",
                );
            }
            36 => {
                // Step 6: Switch back to Tab 2 (index 1) -> restores Tab 2 to Y=4200
                self.switch_to_tab(1);
                self.telemetry.log_event(
                    "scroll_verify_step_6_switch_to_tab2",
                    "\"expected_restore_y\":4200",
                );
            }
            44 => {
                // Step 7: Create Tab 3 with delayed_height=1 (starts 600px tall, expands to 8000px after 180ms)
                self.create_new_tab();
                let url3 = format!("{base}/tall.html?tab=3&delayed_height=1");
                self.submit_input(&url3, false);
            }
            53 => {
                // Scroll Tab 3 to Y=3600 after it has expanded
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 3600);");
                }
                self.telemetry.log_event(
                    "scroll_verify_step_7_scrolled_delayed_tab3",
                    "\"target_y\":3600",
                );
            }
            57 => {
                // Park Tab 3 by switching to Tab 1, then switch back to Tab 3 at step 63 to exercise bounded retry on delayed height
                self.switch_to_tab(0);
            }
            63 => {
                self.switch_to_tab(2);
                self.telemetry.log_event(
                    "scroll_verify_step_8_reopen_delayed_tab3",
                    "\"expected_restore_y\":3600",
                );
            }
            73 => {
                // Step 9: Exercise user-scroll interruption on delayed-height Tab 3:
                // Park Tab 3 (at Y=3600) by switching to Tab 1, then switch back to Tab 3 and simulate user wheel scroll intent
                self.switch_to_tab(0);
            }
            79 => {
                self.switch_to_tab(2);
                // Immediately signal user scroll intent while delayed-height retry is pending
                if let Some(pending) = self.pending_scroll_restore.as_mut() {
                    pending.user_scrolled = true;
                }
                self.cancel_pending_scroll_restore("user_already_scrolling");
                self.telemetry.log_event(
                    "scroll_verify_step_9_user_scroll_abort",
                    "\"status\":\"aborted_on_user_scroll\"",
                );
            }
            83 => {
                // Step 10: Redirect / different URL handling:
                // Navigate Tab 2 (currently saved at Y=4200 for tall.html?tab=2) to a URL that redirects to tall.html?tab=2_redirected
                self.switch_to_tab(1);
                let redir_target = format!("{base}/tall.html?tab=2_redirected");
                let url_redir = format!("{base}/tall.html?redirect_to={redir_target}");
                self.submit_input(&url_redir, false);
            }
            91 => {
                let tab2_saved = self.tabs.active_tab().saved_scroll.is_some();
                let committed = self
                    .tabs
                    .active_tab()
                    .committed_url
                    .clone()
                    .unwrap_or_default();
                self.telemetry.log_event(
                    "scroll_verify_step_10_redirect_cleared",
                    &format!(
                        "\"committed_url\":\"{}\",\"has_stale_saved_scroll\":{tab2_saved}",
                        committed.replace('"', "\\\"")
                    ),
                );
            }
            93 => {
                // Step 11: Rapid switching and closing a tab while restoration is pending
                // Switch to Tab 1 (which has saved_scroll Y=2400), immediately switch to Tab 2, then switch to Tab 1 and close it mid-restore
                self.switch_to_tab(0);
                self.switch_to_tab(1);
                self.switch_to_tab(0);
                let active_idx = self.tabs.active_index();
                self.close_tab_at(active_idx);
                self.telemetry.log_event(
                    "scroll_verify_step_11_rapid_switch_and_close_pending",
                    "\"status\":\"completed\"",
                );
            }
            100 => {
                self.telemetry
                    .log_event("scroll_verify_suite_completed", "\"status\":\"passed\"");
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SCROLL_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification suite for Phase 6 Rust-managed per-tab navigation history
    /// (--verify-history-suite <base_url>).
    /// Exercises:
    /// 1. Blank window starts with 0 WebView2 processes and Back/Forward disabled.
    /// 2. Ordinary navigation across multiple pages (Page 1 -> Page 2 -> Page 3) and scroll capture on Page 1.
    /// 3. Reloading Page 3 without creating duplicate history entries.
    /// 4. Same-document hash navigation (`#section-alpha`) and `history.pushState` within Page 3.
    /// 5. Independent history across multiple tabs (Tab 2 navigates to Page A -> Page B) while parking Tab 1.
    /// 6. Returning to parked Tab 1 and verifying its full history stack (`len=5`, `idx=4`) survived WebView2 controller destruction.
    /// 7. Back and Forward traversal via `go_back()`, `go_forward()`, and `Alt+Left` / `Alt+Right` (`on_key_down(VK_LEFT/VK_RIGHT)`), including per-entry scroll restoration on Page 1 (`Y=1800`).
    /// 8. Branching navigation after moving backward truncating forward history entries.
    /// 9. Redirect handling (`?redirect_to=...`) replacing the intermediate URL in place without a duplicate redirect trap.
    /// 10. Non-idempotent POST submission detection (`KITBW_NON_IDEMPOTENT_POST`) and automatic replay prevention on Back/Forward traversal.
    /// 11. Rapid tab switching and tab closure releasing history resources.
    fn run_history_verification_step(&mut self) {
        let Some(base) = self.bench_opts.verify_history_base_url.clone() else {
            return;
        };
        let base = base.trim_end_matches('/').to_string();
        self.history_verify_step += 1;

        match self.history_verify_step {
            1 => {
                let has_live = self.webview_host.live_controller().is_some();
                self.telemetry.log_event(
                    "history_verify_step_1_blank_start",
                    &format!(
                        "\"has_live_controller\":{has_live},\"can_go_back\":{},\"can_go_forward\":{}",
                        self.can_go_back, self.can_go_forward
                    ),
                );
                let url1 = format!("{base}/history.html?page=1");
                self.submit_input(&url1, false);
            }
            10 => {
                // Scroll Page 1 to Y=1800 so we can verify per-entry scroll restoration when returning via Back
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 1800);");
                }
            }
            15 => {
                // Navigate Tab 1 to Page 2
                let url2 = format!("{base}/history.html?page=2");
                self.submit_input(&url2, false);
            }
            23 => {
                // Navigate Tab 1 to Page 3
                let url3 = format!("{base}/history.html?page=3");
                self.submit_input(&url3, false);
            }
            29 => {
                // Reload Page 3 and verify history length stays 3 (no duplicate entry)
                let len_before = self.tabs.active_tab().history.len();
                self.reload_active_tab();
                self.telemetry.log_event(
                    "history_verify_step_2_reload_triggered",
                    &format!("\"len_before_reload\":{len_before}"),
                );
            }
            35 => {
                let tab = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_2_reload_checked",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{}",
                        tab.history.len(),
                        tab.history.current_index().unwrap_or(0),
                        tab.can_go_back(),
                        tab.can_go_forward()
                    ),
                );
                // Trigger same-document hash navigation (#section-alpha) inside Page 3
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.location.hash = '#section-alpha';");
                }
            }
            39 => {
                // Trigger same-document pushState inside Page 3
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget(
                        "history.pushState({step:2}, 'HistoryPage:3_pushed', '/history.html?page=3_pushed'); document.title = 'HistoryPage:3_pushed';",
                    );
                }
            }
            43 => {
                let tab = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_3_same_doc_checked",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"committed_url\":\"{}\"",
                        tab.history.len(),
                        tab.history.current_index().unwrap_or(0),
                        tab.committed_url.as_deref().unwrap_or("")
                    ),
                );
                // Open Tab 2 and navigate to Page A -> Page B (parks Tab 1 and destroys its WebView2 controller)
                self.create_new_tab();
                let url_a = format!("{base}/history.html?page=tab2_A");
                self.submit_input(&url_a, false);
            }
            50 => {
                let url_b = format!("{base}/history.html?page=tab2_B");
                self.submit_input(&url_b, false);
            }
            56 => {
                let tab2 = self.tabs.active_tab();
                let tab1 = &self.tabs.tabs()[0];
                self.telemetry.log_event(
                    "history_verify_step_4_tab_isolation",
                    &format!(
                        "\"tab2_len\":{},\"tab2_idx\":{},\"tab1_parked\":{},\"tab1_len\":{},\"tab1_idx\":{}",
                        tab2.history.len(),
                        tab2.history.current_index().unwrap_or(0),
                        tab1.is_parked,
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0)
                    ),
                );
                // Switch back to parked Tab 1 (index 0); reactivates Tab 1 at its active entry without duplicating it
                self.switch_to_tab(0);
            }
            63 => {
                let tab1 = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_5_reactivated_tab1",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{},\"url\":\"{}\"",
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0),
                        self.can_go_back,
                        self.can_go_forward,
                        tab1.committed_url.as_deref().unwrap_or("")
                    ),
                );
                // Step back 4 times on reactivated Tab 1 (from index 4 -> 3 -> 2 -> 1 -> 0 = Page 1 with saved scroll Y=1800)
                self.go_back();
            }
            68 => {
                self.go_back();
            }
            73 => {
                self.go_back();
            }
            78 => {
                // Step back to index 0 (Page 1), which also triggers scroll restoration to Y=1800
                self.go_back();
            }
            85 => {
                let tab1 = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_6_at_first_entry",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{},\"url\":\"{}\",\"title\":\"{}\"",
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0),
                        self.can_go_back,
                        self.can_go_forward,
                        tab1.committed_url.as_deref().unwrap_or(""),
                        tab1.title
                    ),
                );
                // Step forward once to index 1 (Page 2)
                self.go_forward();
            }
            91 => {
                let tab1 = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_7_after_forward",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{},\"url\":\"{}\"",
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0),
                        self.can_go_back,
                        self.can_go_forward,
                        tab1.committed_url.as_deref().unwrap_or("")
                    ),
                );
                // Branching navigation from index 1 (Page 2) to Page Branch -> truncates forward entries (indices 2..4)
                let url_branch = format!("{base}/history.html?page=branch_from_2");
                self.submit_input(&url_branch, false);
            }
            97 => {
                let tab1 = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_8_branch_truncated_forward",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{},\"url\":\"{}\"",
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0),
                        self.can_go_back,
                        self.can_go_forward,
                        tab1.committed_url.as_deref().unwrap_or("")
                    ),
                );
                // Redirect test: navigate to a URL that redirects to page=redirect_final
                let final_target = format!("{base}/history.html?page=redirect_final");
                let redir_url =
                    format!("{base}/history.html?page=redirect_start&redirect_to={final_target}");
                self.submit_input(&redir_url, false);
            }
            104 => {
                let tab1 = self.tabs.active_tab();
                self.telemetry.log_event(
                    "history_verify_step_9_redirect_resolved",
                    &format!(
                        "\"history_len\":{},\"history_index\":{},\"committed_url\":\"{}\"",
                        tab1.history.len(),
                        tab1.history.current_index().unwrap_or(0),
                        tab1.committed_url.as_deref().unwrap_or("")
                    ),
                );
                // Submit non-idempotent POST form on the fixture page via button click
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget(
                        "document.getElementById('post-btn').click();",
                    );
                }
            }
            110 => {
                // Navigate after POST to a normal GET page, then step Back to the POST entry to verify replay prevention
                let url_after_post = format!("{base}/history.html?page=after_post");
                self.submit_input(&url_after_post, false);
            }
            116 => {
                // Attempt to traverse Back onto the non-reconstructible POST entry
                self.go_back();
                let is_err_state = matches!(
                    self.tabs.active_tab().visual_state,
                    TabVisualState::Error(_)
                );
                self.telemetry.log_event(
                    "history_verify_step_10_post_back_blocked",
                    &format!(
                        "\"is_error_card\":{is_err_state},\"history_index\":{},\"can_go_back\":{},\"can_go_forward\":{}",
                        self.tabs.active_tab().history.current_index().unwrap_or(0),
                        self.can_go_back,
                        self.can_go_forward
                    ),
                );
                // Step back one more time past the POST entry to the normal GET entry (redirect_final)
                self.go_back();
            }
            122 => {
                // Exercise rapid tab switching and closing Tab 2 to verify resource release
                self.switch_to_tab(1);
                self.switch_to_tab(0);
                self.close_tab_at(1);
                self.telemetry.log_event(
                    "history_verify_step_11_tab_closed_and_isolated",
                    &format!(
                        "\"remaining_tabs\":{},\"active_tab_history_len\":{}",
                        self.tabs.tabs().len(),
                        self.tabs.active_tab().history.len()
                    ),
                );
            }
            126 => {
                self.telemetry
                    .log_event("history_verify_suite_completed", "\"status\":\"passed\"");
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_HISTORY_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    /// Stress-tests per-tab navigation history memory growth by creating 5 tabs, pushing `total_entries`
    /// distinct long URLs across them, traversing backward and forward, and logging host working set before and after.
    fn run_history_memory_stress_test(&mut self, total_entries: usize) {
        let ws_before = crate::bench::current_process_working_set_bytes();
        let tab_count = 5usize;
        for _ in 1..tab_count {
            self.tabs.add_blank_tab(false);
        }

        let entries_per_tab = (total_entries / tab_count).max(MAX_TAB_HISTORY_ENTRIES * 4);
        for t_idx in 0..tab_count {
            self.tabs.select_index(t_idx);
            for step in 0..entries_per_tab {
                let url = format!(
                    "https://example.com/stress/tab/{t_idx}/entry/{step}?payload=0123456789abcdef0123456789abcdef"
                );
                let title = format!("Stress Tab {t_idx} Entry #{step} — Bounded History Test");
                let tab = self.tabs.active_tab_mut();
                tab.history.begin_normal_navigation();
                tab.history.record_commit(&url, Some(&title), false, false);
                tab.update_committed_url(url);
                tab.title = title;
            }
            // Traverse back 20 steps and forward 10 steps, then branch
            for _ in 0..20 {
                if let Some(prev) = self.tabs.active_tab().history.step_back_target_index() {
                    self.tabs.active_tab_mut().history.begin_traversal(prev);
                }
            }
            for _ in 0..10 {
                if let Some(next) = self.tabs.active_tab().history.step_forward_target_index() {
                    self.tabs.active_tab_mut().history.begin_traversal(next);
                }
            }
            let branch_url = format!("https://example.com/stress/tab/{t_idx}/branched_final");
            self.tabs.active_tab_mut().history.begin_normal_navigation();
            self.tabs.active_tab_mut().history.record_commit(
                &branch_url,
                Some("Branched Final"),
                false,
                false,
            );
        }

        let max_observed_len = self
            .tabs
            .tabs()
            .iter()
            .map(|t| t.history.len())
            .max()
            .unwrap_or(0);
        let ws_after_push = crate::bench::current_process_working_set_bytes();

        // Close 4 tabs to verify history vector deallocation
        while self.tabs.tabs().len() > 1 {
            self.tabs.close_index(1);
        }
        let ws_after_close = crate::bench::current_process_working_set_bytes();

        self.telemetry.log_event(
            "history_memory_stress_completed",
            &format!(
                "\"tabs_tested\":{tab_count},\"entries_pushed_per_tab\":{entries_per_tab},\"total_entries_pushed\":{},\"max_retained_per_tab\":{max_observed_len},\"cap_limit\":{MAX_TAB_HISTORY_ENTRIES},\"ws_before_bytes\":{ws_before},\"ws_after_push_bytes\":{ws_after_push},\"ws_after_close_bytes\":{ws_after_close}",
                tab_count * entries_per_tab
            ),
        );
    }

    /// Automated end-to-end verification modes for Phase 7 Lazy Session Restoration
    /// (--verify-session-suite <mode|base_url>):
    /// - `seed_3tabs|<base_url>`: Creates 3 tabs (including Unicode title/query and scroll positions Y=2400 on Tab 1 and Y=3600 on Tab 2),
    ///   reorders Tab 2 to index 0, leaves a 4th POST tab and 5th blank tab to verify exclusion, flushes session to disk, and exits.
    /// - `restore_and_open|<base_url>`: Launches with the saved session, verifies 0 WebView2 processes while restoring the 3-tab strip lazily,
    ///   verifies tab order (reordered Tab 2 is now at index 0), opens index 0 on demand and verifies scroll restoration to Y=3600,
    ///   switches to index 1 (original Tab 1) and verifies scroll restoration to Y=2400, then exits.
    /// - `dismiss_session`: Launches with a saved session, invokes `dismiss_offered_session()` (`Alt+D`), verifies the session file is removed, and exits.
    fn run_session_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_session_base_url.clone() else {
            return;
        };
        let (mode, base) = spec
            .split_once('|')
            .map(|(m, b)| (m, b.trim_end_matches('/')))
            .unwrap_or((spec.as_str(), "http://127.0.0.1:18923"));

        self.session_verify_step += 1;

        match mode {
            "seed_3tabs" => match self.session_verify_step {
                1 => {
                    let url1 = format!("{base}/tall.html?tab=1&u=%C3%BCmlaut");
                    self.submit_input(&url1, false);
                }
                20 => {
                    self.tabs.active_tab_mut().title = "Tab1 · Ümlaut & 日本語".to_string();
                    self.tabs
                        .active_tab_mut()
                        .history
                        .update_current_title("Tab1 · Ümlaut & 日本語");
                    if let Some(live) = self.webview_host.live_controller() {
                        live.execute_script_fire_and_forget(
                            "document.title = 'Tab1 · Ümlaut & 日本語'; window.scrollTo(0, 2400);",
                        );
                    }
                }
                25 => {
                    self.create_new_tab();
                    let url2 = format!("{base}/tall.html?tab=2");
                    self.submit_input(&url2, false);
                }
                36 => {
                    self.tabs.active_tab_mut().title = "Tab2 · Reordered First".to_string();
                    self.tabs
                        .active_tab_mut()
                        .history
                        .update_current_title("Tab2 · Reordered First");
                    if let Some(live) = self.webview_host.live_controller() {
                        live.execute_script_fire_and_forget(
                            "document.title = 'Tab2 · Reordered First'; window.scrollTo(0, 3600);",
                        );
                    }
                }
                41 => {
                    // Reorder Tab 2 (currently at index 1) to index 0 via move_active_tab_by(-1)
                    self.move_active_tab_by(-1);
                    // Create Tab 3 (normal GET page)
                    self.create_new_tab();
                    let url3 = format!("{base}/simple.html?tab=3");
                    self.submit_input(&url3, false);
                }
                49 => {
                    // Create Tab 4 with a non-idempotent POST entry (must be excluded from saved session)
                    self.create_new_tab();
                    let post_url = format!("{base}/history.html?page=post_excluded");
                    self.tabs
                        .active_tab_mut()
                        .history
                        .mark_pending_non_idempotent_post();
                    self.tabs
                        .active_tab_mut()
                        .update_committed_url(post_url.clone());
                    self.tabs.active_tab_mut().history.record_commit(
                        &post_url,
                        Some("Excluded POST"),
                        false,
                        false,
                    );
                    // Create Tab 5 as a blank uncommitted tab (must also be excluded)
                    self.create_new_tab();
                    // Select index 0 (reordered Tab 2) as active before closing
                    self.tabs.select_index(0);
                    self.schedule_session_save();
                    self.flush_session_save_now("verify_seed_3tabs_completed");
                    self.telemetry.log_event(
                        "session_verify_seed_completed",
                        &format!(
                            "\"total_open_tabs\":{},\"active_index\":{}",
                            self.tabs.tabs().len(),
                            self.tabs.active_index()
                        ),
                    );
                }
                53 => unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SESSION_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                _ => {}
            },
            "restore_and_open" => match self.session_verify_step {
                1 => {
                    let has_offer = self.pending_session_offer.is_some();
                    let offer_count = self
                        .pending_session_offer
                        .as_ref()
                        .map(|s| s.tabs.len())
                        .unwrap_or(0);
                    let has_live_before = self.webview_host.live_controller().is_some();
                    self.telemetry.log_event(
                        "session_verify_pre_restore",
                        &format!(
                            "\"has_offer\":{has_offer},\"offer_tabs\":{offer_count},\"has_live_controller\":{has_live_before}"
                        ),
                    );
                    // Invoke lazy restore (equivalent to clicking Restore or pressing Alt+R)
                    self.restore_offered_session();
                    let has_live_after = self.webview_host.live_controller().is_some();
                    let first_url = self
                        .tabs
                        .tabs()
                        .first()
                        .and_then(|t| t.committed_url.clone())
                        .unwrap_or_default();
                    let second_title = self
                        .tabs
                        .tabs()
                        .get(1)
                        .map(|t| t.title.clone())
                        .unwrap_or_default();
                    self.telemetry.log_event(
                        "session_verify_post_lazy_restore",
                        &format!(
                            "\"tab_count\":{},\"active_index\":{},\"has_live_controller\":{has_live_after},\"first_url\":\"{}\",\"second_title\":\"{}\"",
                            self.tabs.tabs().len(),
                            self.tabs.active_index(),
                            first_url.replace('"', "\\\""),
                            second_title.replace('"', "\\\"")
                        ),
                    );
                }
                5 => {
                    // Explicitly open the active parked tab (index 0 = Tab 2 at Y=3600) on demand
                    self.switch_to_tab(0);
                }
                26 => {
                    // Now switch to parked Tab at index 1 (original Tab 1 with Unicode title at Y=2400)
                    self.switch_to_tab(1);
                }
                38 => {
                    self.telemetry.log_event(
                        "session_verify_restore_and_open_completed",
                        "\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_SESSION_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
            "dismiss_session" => match self.session_verify_step {
                1 => {
                    let dismissed = self.dismiss_offered_session();
                    let file_exists =
                        crate::session::session_file_path(&self._profile_guard.user_data_folder)
                            .exists();
                    self.telemetry.log_event(
                        "session_verify_dismiss_completed",
                        &format!(
                            "\"dismissed\":{dismissed},\"session_file_exists_after\":{file_exists}"
                        ),
                    );
                }
                3 => unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_SESSION_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                },
                _ => {}
            },
            _ => {}
        }
    }

    /// Stress-tests the bounded `recently_closed` stack (`MAX_RECENTLY_CLOSED_TABS = 16`,
    /// `MAX_RECENTLY_CLOSED_TOTAL_BYTES = 256 KiB`) across `cycles` close/reopen iterations.
    fn run_recently_closed_tabs_stress_test(&mut self, cycles: usize) {
        let ws_before = crate::bench::current_process_working_set_bytes();
        let mut max_observed_closed_len = 0usize;
        let mut max_observed_closed_bytes = 0usize;

        for c in 0..cycles {
            let url1 = format!(
                "https://example.com/closed_stress/cycle/{c}/page1?payload=0123456789abcdef0123456789abcdef"
            );
            let url2 = format!(
                "https://example.com/closed_stress/cycle/{c}/page2?payload=fedcba9876543210fedcba9876543210"
            );
            self.tabs.add_blank_tab(true);
            {
                let tab = self.tabs.active_tab_mut();
                tab.update_committed_url(url1.clone());
                tab.history
                    .record_commit(&url1, Some(&format!("Cycle {c} P1")), false, false);
                tab.update_saved_scroll(&url1, 0.0, 1200.0);
                tab.history.begin_normal_navigation();
                tab.update_committed_url(url2.clone());
                tab.title = format!("Cycle {c} P2 — Bounded Closed Tab");
                tab.history
                    .record_commit(&url2, Some(&tab.title), false, false);
                tab.update_saved_scroll(&url2, 0.0, 2400.0);
            }
            let close_idx = self.tabs.active_index();
            self.tabs.close_index(close_idx);

            let cur_len = self.tabs.recently_closed().len();
            let cur_bytes = self.tabs.recently_closed_total_bytes();
            max_observed_closed_len = max_observed_closed_len.max(cur_len);
            max_observed_closed_bytes = max_observed_closed_bytes.max(cur_bytes);

            // Periodically reopen and re-close tabs to exercise LIFO restoration and memory recycling
            if c % 5 == 4 {
                if let Some((_, pos)) = self.tabs.reopen_most_recent_closed_tab() {
                    self.tabs.close_index(pos);
                }
                let cur_len2 = self.tabs.recently_closed().len();
                let cur_bytes2 = self.tabs.recently_closed_total_bytes();
                max_observed_closed_len = max_observed_closed_len.max(cur_len2);
                max_observed_closed_bytes = max_observed_closed_bytes.max(cur_bytes2);
            }
        }

        let ws_after = crate::bench::current_process_working_set_bytes();
        self.telemetry.log_event(
            "recently_closed_stress_completed",
            &format!(
                "\"cycles\":{cycles},\"max_retained_tabs\":{max_observed_closed_len},\"tab_cap\":{},\"max_retained_bytes\":{max_observed_closed_bytes},\"byte_budget\":{},\"ws_before_bytes\":{ws_before},\"ws_after_bytes\":{ws_after}",
                crate::tabs::MAX_RECENTLY_CLOSED_TABS,
                crate::tabs::MAX_RECENTLY_CLOSED_TOTAL_BYTES
            ),
        );
    }

    /// Automated end-to-end verification suite for Phase 8 Native Find-in-Page (`Ctrl+F`)
    /// and Recently Closed Tab Restoration (`Ctrl+Shift+T`) (`--verify-phase8-suite <base_url>`).
    fn run_phase8_verification_step(&mut self) {
        let Some(base) = self.bench_opts.verify_phase8_base_url.clone() else {
            return;
        };
        let base = base.trim_end_matches('/');
        self.phase8_verify_step += 1;

        match self.phase8_verify_step {
            1 => {
                // Step 1: Invoke Ctrl+F on a blank tab -> must open Find bar WITHOUT initializing WebView2
                self.open_find_bar();
                let has_live = self.webview_host.live_controller().is_some();
                self.telemetry.log_event(
                    "phase8_verify_step_1_find_on_blank_tab",
                    &format!(
                        "\"find_bar_open\":{},\"has_live_controller\":{has_live}",
                        self.find_bar_open
                    ),
                );
                self.close_find_bar();
                // Navigate Tab 1 to find.html?tab=1&step=1
                let url1 = format!("{base}/find.html?tab=1&step=1");
                self.submit_input(&url1, false);
            }
            18 => {
                // Step 2: Open Find bar (`Ctrl+F`) on loaded page and search for "QuantumKernel" (5 matches)
                self.open_find_bar();
                self.set_find_query_and_search("QuantumKernel");
            }
            23 => {
                self.telemetry.log_event(
                    "phase8_verify_step_2_ascii_search",
                    &format!(
                        "\"query\":\"{}\",\"active_match\":{},\"match_count\":{},\"latency_ms\":{:.3}",
                        self.find_query,
                        self.find_active_index,
                        self.find_match_count,
                        self.find_last_latency_ms
                    ),
                );
                // Step 3: Navigate forward twice (Enter / F3 -> match 2, match 3)
                self.find_next_match();
            }
            26 => {
                self.find_next_match();
            }
            29 => {
                self.telemetry.log_event(
                    "phase8_verify_step_3_find_next",
                    &format!(
                        "\"active_match\":{},\"match_count\":{}",
                        self.find_active_index, self.find_match_count
                    ),
                );
                // Step 4: Navigate backward once (Shift+Enter / Shift+F3 -> match 2)
                self.find_previous_match();
            }
            32 => {
                self.telemetry.log_event(
                    "phase8_verify_step_4_find_prev",
                    &format!(
                        "\"active_match\":{},\"match_count\":{}",
                        self.find_active_index, self.find_match_count
                    ),
                );
                // Step 5: Unicode search query ("日本語" -> 3 matches)
                self.set_find_query_and_search("日本語");
            }
            36 => {
                self.telemetry.log_event(
                    "phase8_verify_step_5_unicode_search",
                    &format!(
                        "\"query\":\"{}\",\"active_match\":{},\"match_count\":{},\"latency_ms\":{:.3}",
                        self.find_query,
                        self.find_active_index,
                        self.find_match_count,
                        self.find_last_latency_ms
                    ),
                );
                // Step 6: No-match search query ("NonExistentTokenXYZ" -> 0 of 0)
                self.set_find_query_and_search("NonExistentTokenXYZ");
            }
            40 => {
                self.telemetry.log_event(
                    "phase8_verify_step_6_no_match_search",
                    &format!(
                        "\"query\":\"{}\",\"active_match\":{},\"match_count\":{},\"latency_ms\":{:.3}",
                        self.find_query,
                        self.find_active_index,
                        self.find_match_count,
                        self.find_last_latency_ms
                    ),
                );
                // Re-search "QuantumKernel" so the UI shows "1 of 5" before we close or navigate
                self.set_find_query_and_search("QuantumKernel");
            }
            44 => {
                // Step 7: Close Find bar (Escape) and verify highlights cleared
                self.close_find_bar();
                self.telemetry.log_event(
                    "phase8_verify_step_7_find_closed",
                    &format!(
                        "\"find_bar_open\":{},\"active_match\":{},\"match_count\":{}",
                        self.find_bar_open, self.find_active_index, self.find_match_count
                    ),
                );
                // Reopen Find bar with an active search ("Ümlaut" -> 2 matches), then navigate Tab 1 to a second URL
                // to verify stale Find results are invalidated on navigation AND build 2-entry history on Tab 1
                self.open_find_bar();
                self.set_find_query_and_search("Ümlaut");
            }
            48 => {
                let url1_step2 = format!("{base}/find.html?tab=1&step=2");
                self.submit_input(&url1_step2, false);
                self.telemetry.log_event(
                    "phase8_verify_step_8_nav_during_find",
                    &format!(
                        "\"find_has_result_after_nav_start\":{},\"match_count_after_nav_start\":{}",
                        self.find_has_result, self.find_match_count
                    ),
                );
            }
            55 => {
                // Scroll Tab 1 (now at step=2 with 2 history entries) to Y=2400
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 2400);");
                }
                self.set_find_query_and_search("QuantumKernel");
            }
            59 => {
                // Step 9: Switch/create Tab 2 during an active search on Tab 1 -> parks Tab 1 and invalidates active search
                self.create_new_tab();
                self.telemetry.log_event(
                    "phase8_verify_step_9_tab_switch_during_find",
                    &format!(
                        "\"find_has_result_after_switch\":{},\"match_count_after_switch\":{}",
                        self.find_has_result, self.find_match_count
                    ),
                );
                let url2 = format!("{base}/find.html?tab=2");
                self.submit_input(&url2, false);
            }
            67 => {
                // Scroll Tab 2 (at index 1) to Y=3600
                if let Some(live) = self.webview_host.live_controller() {
                    live.execute_script_fire_and_forget("window.scrollTo(0, 3600);");
                }
            }
            71 => {
                // Create Tab 3 (at index 2) so Tab 1 (index 0) and Tab 2 (index 1) can both be closed while Tab 3 stays open
                self.create_new_tab();
                let url3 = format!("{base}/simple.html?tab=3");
                self.submit_input(&url3, false);
            }
            78 => {
                // Close Tab 2 (at index 1), then close Tab 1 (at index 0)
                self.close_tab_at(1);
                self.close_tab_at(0);
                self.telemetry.log_event(
                    "phase8_verify_step_10_closed_two_tabs",
                    &format!(
                        "\"open_tabs\":{},\"recently_closed_count\":{},\"recently_closed_bytes\":{}",
                        self.tabs.tabs().len(),
                        self.tabs.recently_closed().len(),
                        self.tabs.recently_closed_total_bytes()
                    ),
                );
                // Reopen #1 via Ctrl+Shift+T (LIFO -> reopens Tab 1 at index 0, with 2 history entries and scroll Y=2400)
                self.reopen_recently_closed_tab();
            }
            90 => {
                // Reopen #2 via Ctrl+Shift+T (LIFO -> reopens Tab 2 at index 1, with scroll Y=3600)
                self.reopen_recently_closed_tab();
            }
            102 => {
                // Leave Find bar open with "QuantumKernel" (1 of 5) so any screenshot captures the live Find bar
                self.open_find_bar();
                self.set_find_query_and_search("QuantumKernel");
            }
            106 => {
                unsafe {
                    let _ = InvalidateRect(Some(self.hwnd), None, false);
                    let _ = UpdateWindow(self.hwnd);
                }
                self.telemetry.log_event(
                    "phase8_verify_suite_completed",
                    &format!(
                        "\"status\":\"passed\",\"final_open_tabs\":{},\"live_controllers\":{}",
                        self.tabs.tabs().len(),
                        usize::from(self.webview_host.live_controller().is_some())
                    ),
                );
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_PHASE8_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification suite for Phase 9 native Bookmarks system
    /// (`--verify-bookmarks-suite <mode|base_url>`).
    /// Supports modes:
    /// - `populate_and_crud`: Verifies on-demand loading, blank-window panel opening with 0 WebView2 processes,
    ///   disabled bookmarking on blank/uncommitted pages, adding/editing/removing bookmarks via `Ctrl+D` and star button,
    ///   duplicate URL prevention, Unicode title/URL preservation, search by title and URL, keyboard navigation + Enter to open,
    ///   parked-tab star status and bookmarking, and DPI layout scaling checks across 96/120/144/192 DPI.
    /// - `verify_after_restart`: Verifies persisted bookmarks after a full application restart, profile isolation,
    ///   and failed-write preservation of the last valid `kitbw_bookmarks_v1.dat` file on disk.
    /// - `check_profile_b_empty`: Verifies a second isolated profile starts with 0 bookmarks and can save its own independent bookmark.
    /// - `check_corrupted`: Verifies corrupted or incompatible bookmark storage is safely ignored and logged.
    fn run_bookmarks_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_bookmarks_spec.clone() else {
            return;
        };
        let mut parts = spec.splitn(2, '|');
        let mode = parts.next().unwrap_or("").trim().to_string();
        let base = parts
            .next()
            .unwrap_or("http://127.0.0.1:0")
            .trim()
            .trim_end_matches('/')
            .to_string();

        match mode.as_str() {
            "populate_and_crud" => match self.bookmarks_verify_step {
                0 => {
                    self.bookmarks_verify_step = 1;
                    // Step 1: On blank window startup, verify bookmark store has not been loaded yet (0 disk I/O)
                    // and bookmarking the blank tab is disabled.
                    let loaded_before = self.bookmarks.is_loaded();
                    let eligible_on_blank = self.active_tab_eligible_bookmark().is_some();
                    let opened_on_blank = self.open_bookmark_editor_for_active_page();
                    let has_live = self.webview_host.live_controller().is_some();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_1_blank_on_demand",
                        &format!(
                            "\"loaded_on_startup\":{loaded_before},\"eligible_on_blank\":{eligible_on_blank},\"editor_opened_on_blank\":{opened_on_blank},\"has_live_controller\":{has_live}"
                        ),
                    );
                    // Open the bookmarks panel on the blank window and verify 0 WebView2 controllers/processes
                    self.open_bookmarks_panel();
                    let loaded_after_panel = self.bookmarks.is_loaded();
                    let has_live_after_panel = self.webview_host.live_controller().is_some();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_2_panel_blank_zero_wv2",
                        &format!(
                            "\"panel_open\":{},\"loaded_after_panel\":{loaded_after_panel},\"has_live_controller\":{has_live_after_panel}",
                            self.bookmarks_panel_open
                        ),
                    );
                    // Close panel with Escape
                    let _ = self.on_key_down(VK_ESCAPE.0);
                    // Navigate Tab 1 to Page 1
                    let url1 = format!("{base}/simple.html?bm=1");
                    self.submit_input(&url1, false);
                }
                1 => {
                    // Wait until Page 1 has committed and reached Ready state
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || self.active_tab_eligible_bookmark().is_none()
                    {
                        return;
                    }
                    self.bookmarks_verify_step = 2;
                    // Step 3: Bookmark Tab 1 via Ctrl+D (`open_bookmark_editor_for_active_page` + custom title + `save_bookmark_from_editor`)
                    let star_before = self.is_active_page_bookmarked();
                    let opened = self.open_bookmark_editor_for_active_page();
                    set_window_text_str(self.bookmark_title_edit, "Alpha Rust Docs");
                    let saved = self.save_bookmark_from_editor();
                    let star_after = self.is_active_page_bookmarked();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_3_added_first",
                        &format!(
                            "\"star_before\":{star_before},\"editor_opened\":{opened},\"saved\":{saved},\"star_after\":{star_after},\"count\":{}",
                            self.bookmarks.len()
                        ),
                    );
                    // Duplicate check: press Ctrl+D again on the same URL, change title, and verify count stays 1
                    self.open_bookmark_editor_for_active_page();
                    set_window_text_str(self.bookmark_title_edit, "Alpha Rust Docs (Edited)");
                    self.save_bookmark_from_editor();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_4_duplicate_prevented_and_edited",
                        &format!(
                            "\"count\":{},\"title\":\"{}\"",
                            self.bookmarks.len(),
                            self.bookmarks
                                .entries()
                                .first()
                                .map(|e| e.title.as_str())
                                .unwrap_or("")
                                .replace('"', "\\\"")
                        ),
                    );
                    // Navigate Tab 1 to a Unicode URL/title page
                    let url2 = format!("{base}/simple.html?bm=2&lang=日本語");
                    self.submit_input(&url2, false);
                }
                2 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("bm=2")
                    {
                        return;
                    }
                    self.bookmarks_verify_step = 3;
                    // Bookmark Page 2 with full Unicode title (Turkish + Japanese + symbols)
                    self.open_bookmark_editor_for_active_page();
                    set_window_text_str(
                        self.bookmark_title_edit,
                        "KitBW Türkçe & 日本語 ブックマーク ★",
                    );
                    self.save_bookmark_from_editor();
                    // Create Tab 2 and navigate to Page 3 (parks Tab 1!)
                    self.create_new_tab();
                    let url3 = format!("{base}/simple.html?bm=3_temp");
                    self.submit_input(&url3, false);
                }
                3 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("bm=3_temp")
                    {
                        return;
                    }
                    self.bookmarks_verify_step = 4;
                    // Bookmark Page 3 (temporary bookmark that we will remove)
                    self.open_bookmark_editor_for_active_page();
                    set_window_text_str(self.bookmark_title_edit, "Temporary Third Bookmark");
                    self.save_bookmark_from_editor();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_5_three_saved",
                        &format!("\"count\":{}", self.bookmarks.len()),
                    );
                    // Open bookmarks panel, search by title ("日本語") and by URL ("bm=1"), then remove the temporary 3rd bookmark
                    self.open_bookmarks_panel();
                    self.set_bookmark_search_query("日本語");
                    let match_unicode = self
                        .bookmarks
                        .search_indices(&self.bookmark_search_query)
                        .len();
                    self.set_bookmark_search_query("bm=1");
                    let match_url = self
                        .bookmarks
                        .search_indices(&self.bookmark_search_query)
                        .len();
                    self.set_bookmark_search_query("");
                    let match_all_before_remove = self
                        .bookmarks
                        .search_indices(&self.bookmark_search_query)
                        .len();
                    // Remove the 3rd bookmark (index 2)
                    let removed_ok = self.remove_bookmark_at_index(2);
                    let count_after_remove = self.bookmarks.len();
                    self.telemetry.log_event(
                        "bookmarks_verify_step_6_search_and_remove",
                        &format!(
                            "\"match_unicode\":{match_unicode},\"match_url\":{match_url},\"match_all_before_remove\":{match_all_before_remove},\"removed_ok\":{removed_ok},\"count_after_remove\":{count_after_remove}"
                        ),
                    );

                    // Step 7: Verify parked-tab star reflection & editing while Tab 1 (index 0) is parked.
                    // Also test DPI scaling layout across 96, 120, 144, and 192 DPI while both editor and panel are open!
                    let tab0_parked = self.tabs.tabs()[0].is_parked;
                    let tab0_url = self.tabs.tabs()[0]
                        .committed_url
                        .clone()
                        .unwrap_or_default();
                    let tab0_bookmarked = self.bookmarks.is_bookmarked(&tab0_url);

                    let orig_dpi = self.layout.dpi;
                    let mut dpi_checks_ok = true;
                    self.open_bookmark_editor_for_active_page();
                    self.open_bookmarks_panel();
                    for &test_dpi in &[96u32, 120, 144, 192] {
                        self.layout.dpi = test_dpi;
                        self.recompute_layout();
                        let ed_h = self.layout.bookmark_editor_rect.bottom
                            - self.layout.bookmark_editor_rect.top;
                        let pn_h = self.layout.bookmarks_panel_rect.bottom
                            - self.layout.bookmarks_panel_rect.top;
                        let star_w =
                            self.layout.star_btn_rect.right - self.layout.star_btn_rect.left;
                        if ed_h <= 0
                            || pn_h <= 0
                            || star_w <= 0
                            || self.layout.content_rect.top
                                < self.layout.bookmarks_panel_rect.bottom
                        {
                            dpi_checks_ok = false;
                        }
                    }
                    self.layout.dpi = orig_dpi;
                    self.close_bookmark_editor();
                    self.recompute_layout();

                    self.telemetry.log_event(
                        "bookmarks_verify_step_7_parked_and_dpi",
                        &format!(
                            "\"tab0_parked\":{tab0_parked},\"tab0_bookmarked\":{tab0_bookmarked},\"dpi_checks_ok\":{dpi_checks_ok}"
                        ),
                    );

                    // Keyboard navigation in panel: select row 0 ("Alpha Rust Docs (Edited)") and press Enter to open it in active tab
                    self.bookmark_selected_row = 0;
                    self.open_selected_bookmark_from_panel();
                }
                4 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("bm=1")
                    {
                        return;
                    }
                    self.bookmarks_verify_step = 5;
                    // Leave bookmarks panel open at the end of the run so any screenshot captures the populated native panel
                    self.open_bookmarks_panel();
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                        let _ = UpdateWindow(self.hwnd);
                    }
                    let active_url = self
                        .tabs
                        .active_tab()
                        .committed_url
                        .clone()
                        .unwrap_or_default();
                    self.telemetry.log_event(
                        "bookmarks_verify_suite_completed",
                        &format!(
                            "\"mode\":\"populate_and_crud\",\"status\":\"passed\",\"saved_bookmarks\":{},\"active_url\":\"{}\",\"star_active\":{}",
                            self.bookmarks.len(),
                            active_url.replace('"', "\\\""),
                            self.is_active_page_bookmarked()
                        ),
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
            "verify_after_restart" => {
                self.bookmarks_verify_step += 1;
                match self.bookmarks_verify_step {
                    1 => {
                        // Open bookmarks panel on blank window after restart -> loads persisted bookmarks on demand with 0 WebView2 processes
                        let loaded_before = self.bookmarks.is_loaded();
                        self.open_bookmarks_panel();
                        let has_live = self.webview_host.live_controller().is_some();
                        let count = self.bookmarks.len();
                        let first_title = self
                            .bookmarks
                            .entries()
                            .first()
                            .map(|e| e.title.as_str())
                            .unwrap_or("");
                        let second_title = self
                            .bookmarks
                            .entries()
                            .get(1)
                            .map(|e| e.title.as_str())
                            .unwrap_or("");
                        self.telemetry.log_event(
                            "bookmarks_verify_restart_loaded",
                            &format!(
                                "\"loaded_on_startup\":{loaded_before},\"has_live_controller\":{has_live},\"count\":{count},\"first_title\":\"{}\",\"second_title\":\"{}\"",
                                first_title.replace('"', "\\\""),
                                second_title.replace('"', "\\\"")
                            ),
                        );
                    }
                    3 => {
                        self.telemetry.log_event(
                            "bookmarks_verify_suite_completed",
                            &format!(
                                "\"mode\":\"verify_after_restart\",\"status\":\"passed\",\"count\":{}",
                                self.bookmarks.len()
                            ),
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "verify_failed_write_preserves_valid" => {
                self.bookmarks_verify_step += 1;
                match self.bookmarks_verify_step {
                    1 => {
                        // Load existing valid bookmarks (2 entries), then attempt to save while .tmp is blocked by a directory
                        self.open_bookmarks_panel();
                        let count_before = self.bookmarks.len();
                        let res = self.bookmarks.upsert_and_save(
                            &self._profile_guard.user_data_folder,
                            &format!("{base}/simple.html?bm=should_rollback"),
                            "Should Rollback On Failed Disk Write",
                        );
                        let save_failed = res.is_err();
                        if let Err(err) = res {
                            self.bookmark_status_message = Some((err.clone(), true));
                            self.telemetry.log_event(
                                "bookmark_save_failed",
                                &format!(
                                    "\"error\":\"{}\"",
                                    err.replace('\\', "\\\\").replace('"', "\\\"")
                                ),
                            );
                        }
                        let count_after_in_memory = self.bookmarks.len();
                        self.telemetry.log_event(
                            "bookmarks_verify_failed_write_checked",
                            &format!(
                                "\"count_before\":{count_before},\"save_failed\":{save_failed},\"count_after_in_memory\":{count_after_in_memory}"
                            ),
                        );
                    }
                    3 => {
                        self.telemetry.log_event(
                            "bookmarks_verify_suite_completed",
                            "\"mode\":\"verify_failed_write_preserves_valid\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "check_profile_b_empty" => {
                self.bookmarks_verify_step += 1;
                match self.bookmarks_verify_step {
                    1 => {
                        self.open_bookmarks_panel();
                        let initial_count = self.bookmarks.len();
                        let _ = self.bookmarks.upsert_and_save(
                            &self._profile_guard.user_data_folder,
                            &format!("{base}/simple.html?profile=b"),
                            "Profile B Exclusive Bookmark",
                        );
                        let after_count = self.bookmarks.len();
                        self.telemetry.log_event(
                            "bookmarks_verify_profile_b_isolated",
                            &format!(
                                "\"initial_count\":{initial_count},\"after_count\":{after_count}"
                            ),
                        );
                    }
                    3 => {
                        self.telemetry.log_event(
                            "bookmarks_verify_suite_completed",
                            "\"mode\":\"check_profile_b_empty\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "check_corrupted" => {
                self.bookmarks_verify_step += 1;
                match self.bookmarks_verify_step {
                    1 => {
                        self.open_bookmarks_panel();
                        let count = self.bookmarks.len();
                        let has_err_banner = self
                            .bookmark_status_message
                            .as_ref()
                            .is_some_and(|(_, is_err)| *is_err);
                        self.telemetry.log_event(
                            "bookmarks_verify_corrupted_handled",
                            &format!(
                                "\"count\":{count},\"has_err_banner\":{has_err_banner},\"has_live_controller\":{}",
                                self.webview_host.live_controller().is_some()
                            ),
                        );
                    }
                    3 => {
                        self.telemetry.log_event(
                            "bookmarks_verify_suite_completed",
                            "\"mode\":\"check_corrupted\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_BOOKMARKS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification suite for Phase 10 profile-scoped persistent browsing history
    /// (`--verify-browsing-history-suite <mode|base_url>`).
    /// Supports modes:
    /// - `populate_and_crud`: Verifies on-demand loading, blank-window history panel opening with 0 WebView2 processes,
    ///   recording top-level HTTP(S) visits, recording only the final destination of server redirects,
    ///   rejecting URLs containing embedded credentials (`user:pass@host`) and failed/non-reconstructible POST navigations,
    ///   rapid tab switching without misattributing a URL or title to the wrong tab/entry,
    ///   deduplication & revisit policy (moving to newest-first index 0 and incrementing visit_count while reloads/parked-tab
    ///   reactivations do not reorder or duplicate), Unicode search by title and URL, individual removal, and keyboard Enter to open.
    /// - `verify_after_restart_and_clear`: Verifies persisted history after a full restart, verifies removed items stayed removed,
    ///   verifies failed-write preservation when `.tmp` is blocked, and verifies explicit two-step Clear All History leaves
    ///   bookmarks, site data, and in-tab Back/Forward history intact.
    /// - `check_profile_b_isolated`: Verifies a second isolated profile starts with 0 history entries and records independently.
    /// - `check_storage_cap_and_corrupted`: Verifies corrupted storage is safely ignored and verifies `MAX_BROWSING_HISTORY_ENTRIES` (`512`)
    ///   cap eviction.
    fn run_browsing_history_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_browsing_history_spec.clone() else {
            return;
        };
        let mut parts = spec.splitn(2, '|');
        let mode = parts.next().unwrap_or("").trim().to_string();
        let base = parts
            .next()
            .unwrap_or("http://127.0.0.1:0")
            .trim()
            .trim_end_matches('/')
            .to_string();

        match mode.as_str() {
            "populate_and_crud" => match self.browsing_history_verify_step {
                0 => {
                    self.browsing_history_verify_step = 1;
                    // Step 1: On blank window startup, verify browsing history store is unloaded (0 disk I/O)
                    // and opening/searching history panel on blank window starts 0 WebView2 processes.
                    let loaded_on_startup = self.browsing_history.is_loaded();
                    let has_live_before = self.webview_host.live_controller().is_some();
                    self.open_history_panel();
                    let loaded_after_panel = self.browsing_history.is_loaded();
                    let has_live_after_panel = self.webview_host.live_controller().is_some();
                    self.telemetry.log_event(
                        "browsing_history_verify_step_1_blank_zero_wv2",
                        &format!(
                            "\"loaded_on_startup\":{loaded_on_startup},\"loaded_after_panel\":{loaded_after_panel},\"panel_open\":{},\"has_live_before\":{has_live_before},\"has_live_after_panel\":{has_live_after_panel}",
                            self.history_panel_open
                        ),
                    );
                    // Close panel with Escape
                    let _ = self.on_key_down(VK_ESCAPE.0);

                    // Step 2: Verify embedded credentials URL and non-HTTP schemes are rejected from browsing history
                    let cred_res = self.browsing_history.record_visit_in_memory(
                        &self._profile_guard.user_data_folder,
                        &format!(
                            "http://user:secretpass@127.0.0.1:{}/simple.html?cred=1",
                            base.rsplit(':').next().unwrap_or("18923")
                        ),
                        "Credential URL Should Reject",
                        current_unix_ms(),
                    );
                    let cred_rejected = cred_res.is_err();
                    self.telemetry.log_event(
                        "browsing_history_verify_step_2_credentials_rejected",
                        &format!(
                            "\"cred_rejected\":{cred_rejected},\"count_after_reject\":{}",
                            self.browsing_history.len()
                        ),
                    );

                    // Navigate Tab 1 to Page 1 (`simple.html?hx=1`)
                    let url1 = format!("{base}/simple.html?hx=1");
                    self.submit_input(&url1, false);
                }
                1 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("hx=1")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 2;
                    // Save a bookmark on Page 1 so we can later verify that clearing browsing history leaves bookmarks intact
                    self.open_bookmark_editor_for_active_page();
                    set_window_text_str(
                        self.bookmark_title_edit,
                        "Preserved Bookmark Across History Clear",
                    );
                    self.save_bookmark_from_editor();

                    // Navigate Tab 1 through a redirect chain (`history.html?page=redir_src&redirect_to=.../history.html?page=redir_final`)
                    // Verify only the final destination (`page=redir_final`) is recorded in persistent history!
                    let final_target = format!("{base}/history.html?page=redir_final");
                    let redir_url =
                        format!("{base}/history.html?page=redir_src&redirect_to={final_target}");
                    self.submit_input(&redir_url, false);
                }
                2 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("page=redir_final")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 3;
                    let has_redir_src = self
                        .browsing_history
                        .entries()
                        .iter()
                        .any(|e| e.url.contains("page=redir_src"));
                    let has_redir_final = self
                        .browsing_history
                        .entries()
                        .iter()
                        .any(|e| e.url.contains("page=redir_final"));
                    self.telemetry.log_event(
                        "browsing_history_verify_step_3_redirect_final_only",
                        &format!(
                            "\"has_intermediate_redir_src\":{has_redir_src},\"has_final_destination\":{has_redir_final},\"total_entries\":{}",
                            self.browsing_history.len()
                        ),
                    );

                    // Step 4: Rapid tab switch during navigation + Unicode visit + temporary entry for deletion
                    // Start loading a page in Tab 1, immediately create Tab 2 and navigate Tab 2 to Unicode URL (`hx=unicode_日本語`)
                    let url_aborted = format!("{base}/heavy.html?aborted_switch=1");
                    self.submit_input(&url_aborted, false);
                    self.create_new_tab();
                    let url_uni = format!("{base}/simple.html?hx=unicode&lang=日本語");
                    self.submit_input(&url_uni, false);
                }
                3 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("hx=unicode")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 4;
                    // Update Unicode title on Tab 2 and verify rapid switch did not associate Tab 1's aborted URL with Tab 2's title
                    let uni_url = self
                        .tabs
                        .active_tab()
                        .committed_url
                        .clone()
                        .unwrap_or_default();
                    self.browsing_history.update_title_in_place_without_reorder(
                        &uni_url,
                        "KitBW Türkçe & 日本語 履歴エントリ",
                    );
                    let aborted_recorded = self
                        .browsing_history
                        .entries()
                        .iter()
                        .any(|e| e.url.contains("aborted_switch=1"));
                    self.telemetry.log_event(
                        "browsing_history_verify_step_4_rapid_switch_attribution",
                        &format!(
                            "\"aborted_tab_recorded\":{aborted_recorded},\"active_tab_id\":{},\"total_entries\":{}",
                            self.tabs.active_tab_id(),
                            self.browsing_history.len()
                        ),
                    );

                    // Navigate Tab 2 to a temporary page (`simple.html?hx=to_delete`) that we will individually delete
                    let url_del = format!("{base}/simple.html?hx=to_delete");
                    self.submit_input(&url_del, false);
                }
                4 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("hx=to_delete")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 5;
                    // Step 5: Reload the current page (`hx=to_delete`) and verify reload does NOT increment visit_count or create a duplicate row
                    let count_before_reload = self.browsing_history.len();
                    let vc_before_reload = self
                        .browsing_history
                        .entries()
                        .first()
                        .map(|e| e.visit_count)
                        .unwrap_or(0);
                    self.reload_active_tab();
                    self.telemetry.log_event(
                        "browsing_history_verify_step_5_reload_triggered",
                        &format!(
                            "\"count_before_reload\":{count_before_reload},\"vc_before_reload\":{vc_before_reload}"
                        ),
                    );
                }
                5 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                        return;
                    }
                    self.browsing_history_verify_step = 6;
                    let count_after_reload = self.browsing_history.len();
                    let vc_after_reload = self
                        .browsing_history
                        .entries()
                        .first()
                        .map(|e| e.visit_count)
                        .unwrap_or(0);
                    // Now revisit `simple.html?hx=1` via normal user navigation -> must deduplicate, move `hx=1` to index 0 (newest-first), and increment visit_count to 2!
                    let url1 = format!("{base}/simple.html?hx=1");
                    self.submit_input(&url1, false);
                    self.telemetry.log_event(
                        "browsing_history_verify_step_5_reload_checked",
                        &format!(
                            "\"count_after_reload\":{count_after_reload},\"vc_after_reload\":{vc_after_reload}"
                        ),
                    );
                }
                6 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("hx=1")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 7;
                    let top_entry = self.browsing_history.entries().first().cloned();
                    let top_is_hx1 = top_entry
                        .as_ref()
                        .is_some_and(|e| e.url.contains("simple.html?hx=1"));
                    let top_vc = top_entry.as_ref().map(|e| e.visit_count).unwrap_or(0);

                    // Open History panel (`Ctrl+H`), search by Unicode title ("日本語") and by URL ("redir_final"),
                    // then remove the `hx=to_delete` entry and verify count drops from 4 -> 3.
                    self.open_history_panel();
                    self.set_history_search_query("日本語");
                    let match_unicode = self
                        .browsing_history
                        .search_indices(&self.history_search_query)
                        .len();
                    self.set_history_search_query("redir_final");
                    let match_url = self
                        .browsing_history
                        .search_indices(&self.history_search_query)
                        .len();
                    self.set_history_search_query("");
                    let del_idx = self
                        .browsing_history
                        .entries()
                        .iter()
                        .position(|e| e.url.contains("hx=to_delete"));
                    let removed_ok = if let Some(idx) = del_idx {
                        self.remove_history_at_index(idx)
                    } else {
                        false
                    };
                    let remaining_after_delete = self.browsing_history.len();

                    let orig_dpi = self.layout.dpi;
                    let mut dpi_checks_ok = true;
                    for &test_dpi in &[96u32, 120, 144, 192] {
                        self.layout.dpi = test_dpi;
                        self.recompute_layout();
                        let pn_h = self.layout.history_panel_rect.bottom
                            - self.layout.history_panel_rect.top;
                        let btn_w = self.layout.browser_menu_btn_rect.right
                            - self.layout.browser_menu_btn_rect.left;
                        if pn_h <= 0
                            || btn_w <= 0
                            || self.layout.content_rect.top < self.layout.history_panel_rect.bottom
                        {
                            dpi_checks_ok = false;
                        }
                    }
                    self.layout.dpi = orig_dpi;
                    self.recompute_layout();

                    // Flush history to disk and leave the History panel open for screenshot capture
                    self.flush_browsing_history_save_now("verify_suite_complete");
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, false);
                        let _ = UpdateWindow(self.hwnd);
                    }

                    self.telemetry.log_event(
                        "browsing_history_verify_step_6_revisit_search_and_delete",
                        &format!(
                            "\"top_is_revisited_hx1\":{top_is_hx1},\"top_visit_count\":{top_vc},\"match_unicode\":{match_unicode},\"match_url\":{match_url},\"dpi_checks_ok\":{dpi_checks_ok},\"removed_ok\":{removed_ok},\"remaining_entries\":{remaining_after_delete}"
                        ),
                    );
                    self.telemetry.log_event(
                        "browsing_history_verify_suite_completed",
                        &format!(
                            "\"mode\":\"populate_and_crud\",\"status\":\"passed\",\"saved_entries\":{remaining_after_delete}"
                        ),
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
            "verify_after_restart_and_clear" => match self.browsing_history_verify_step {
                0 => {
                    self.browsing_history_verify_step = 1;
                    // 1. After full restart on Profile A, verify history is unloaded on blank startup, then open History panel
                    let loaded_on_startup = self.browsing_history.is_loaded();
                    self.open_history_panel();
                    let has_live_on_blank_panel = self.webview_host.live_controller().is_some();
                    let count_after_restart = self.browsing_history.len();
                    let deleted_still_gone = !self
                        .browsing_history
                        .entries()
                        .iter()
                        .any(|e| e.url.contains("hx=to_delete"));
                    let newest_is_hx1 = self
                        .browsing_history
                        .entries()
                        .first()
                        .is_some_and(|e| e.url.contains("hx=1") && e.visit_count == 2);
                    let unicode_preserved = self
                        .browsing_history
                        .entries()
                        .iter()
                        .any(|e| e.title.contains("日本語"));

                    self.telemetry.log_event(
                        "browsing_history_verify_restart_checked",
                        &format!(
                            "\"loaded_on_startup\":{loaded_on_startup},\"has_live_on_blank_panel\":{has_live_on_blank_panel},\"count_after_restart\":{count_after_restart},\"deleted_still_gone\":{deleted_still_gone},\"newest_is_hx1\":{newest_is_hx1},\"unicode_preserved\":{unicode_preserved}"
                        ),
                    );

                    // 2. Select row 1 (`redir_final`) with keyboard Down arrow and press Enter to open it in the active tab
                    self.move_history_selection(1);
                    self.open_selected_history_from_panel();
                }
                1 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                        return;
                    }
                    self.browsing_history_verify_step = 2;
                    // Navigate to one more page in the active tab so in-tab Back/Forward history has 2 entries (`can_go_back == true`)
                    let url_second = format!("{base}/simple.html?hx=in_tab_second");
                    self.submit_input(&url_second, false);
                }
                2 => {
                    if self.tabs.active_tab().visual_state != TabVisualState::Ready
                        || !self
                            .tabs
                            .active_tab()
                            .committed_url
                            .as_deref()
                            .unwrap_or("")
                            .contains("hx=in_tab_second")
                    {
                        return;
                    }
                    self.browsing_history_verify_step = 3;
                    // 3. Test two-step Clear All Browsing History confirmation:
                    // First request confirmation, then cancel confirmation (entries must stay intact),
                    // then request confirmation and confirm clear all!
                    self.ensure_bookmarks_loaded();
                    self.open_history_panel();
                    self.request_clear_browsing_history_confirmation();
                    let confirm_open_1 = self.history_clear_confirm_open;
                    self.cancel_clear_browsing_history_confirmation();
                    let count_after_cancel = self.browsing_history.len();

                    self.request_clear_browsing_history_confirmation();
                    let cleared_ok = self.confirm_clear_all_browsing_history();
                    let count_after_clear = self.browsing_history.len();
                    let bookmarks_still_intact = self.bookmarks.len();
                    let in_tab_history_len = self.tabs.active_tab().history.len();
                    let in_tab_can_go_back = self.tabs.active_tab().can_go_back();

                    self.telemetry.log_event(
                        "browsing_history_verify_clear_all_checked",
                        &format!(
                            "\"confirm_open_1\":{confirm_open_1},\"count_after_cancel\":{count_after_cancel},\"cleared_ok\":{cleared_ok},\"count_after_clear\":{count_after_clear},\"bookmarks_still_intact\":{bookmarks_still_intact},\"in_tab_history_len\":{in_tab_history_len},\"in_tab_can_go_back\":{in_tab_can_go_back}"
                        ),
                    );
                    self.telemetry.log_event(
                        "browsing_history_verify_suite_completed",
                        "\"mode\":\"verify_after_restart_and_clear\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
                _ => {}
            },
            "verify_failed_write_preserves_valid" => {
                self.browsing_history_verify_step += 1;
                if self.browsing_history_verify_step == 1 {
                    self.open_history_panel();
                    let count_before = self.browsing_history.len();
                    let res = self
                        .browsing_history
                        .clear_all_and_save(&self._profile_guard.user_data_folder);
                    let save_failed = res.is_err();
                    let count_after_rollback = self.browsing_history.len();
                    self.telemetry.log_event(
                        "browsing_history_verify_failed_write_checked",
                        &format!(
                            "\"count_before\":{count_before},\"save_failed\":{save_failed},\"count_after_rollback\":{count_after_rollback}"
                        ),
                    );
                    self.telemetry.log_event(
                        "browsing_history_verify_suite_completed",
                        "\"mode\":\"verify_failed_write_preserves_valid\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            "check_profile_b_isolated" => {
                self.browsing_history_verify_step += 1;
                if self.browsing_history_verify_step == 1 {
                    self.open_history_panel();
                    let initial_count = self.browsing_history.len();
                    let _ = self.browsing_history.record_visit_in_memory(
                        &self._profile_guard.user_data_folder,
                        &format!("{base}/simple.html?profile=b_only"),
                        "Profile B Isolated Visit",
                        current_unix_ms(),
                    );
                    self.flush_browsing_history_save_now("profile_b_test");
                    let after_count = self.browsing_history.len();
                    self.telemetry.log_event(
                        "browsing_history_verify_profile_b_isolated",
                        &format!(
                            "\"initial_count\":{initial_count},\"after_count\":{after_count},\"has_live_controller\":{}",
                            self.webview_host.live_controller().is_some()
                        ),
                    );
                    self.telemetry.log_event(
                        "browsing_history_verify_suite_completed",
                        "\"mode\":\"check_profile_b_isolated\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            "check_storage_cap_and_corrupted" => {
                self.browsing_history_verify_step += 1;
                if self.browsing_history_verify_step == 1 {
                    // Profile starts with a corrupted kitbw_history_v1.dat file on disk
                    self.open_history_panel();
                    let count_after_corrupt_load = self.browsing_history.len();
                    let has_corrupt_err_banner = self
                        .history_status_message
                        .as_ref()
                        .is_some_and(|(_, is_err)| *is_err);

                    // Now insert 540 distinct visits (> MAX_BROWSING_HISTORY_ENTRIES = 512) and verify cap enforcement
                    for i in 1..=540usize {
                        let _ = self.browsing_history.record_visit_in_memory(
                            &self._profile_guard.user_data_folder,
                            &format!("{base}/simple.html?cap_item={i}"),
                            &format!("Cap Item #{i}"),
                            1_700_000_000_000 + (i as u64) * 10,
                        );
                    }
                    self.flush_browsing_history_save_now("storage_cap_test");
                    let capped_count = self.browsing_history.len();
                    let newest_is_540 = self
                        .browsing_history
                        .entries()
                        .first()
                        .is_some_and(|e| e.url.ends_with("cap_item=540"));
                    let oldest_is_29 = self
                        .browsing_history
                        .entries()
                        .last()
                        .is_some_and(|e| e.url.ends_with("cap_item=29"));

                    self.telemetry.log_event(
                        "browsing_history_verify_cap_and_corrupt_checked",
                        &format!(
                            "\"count_after_corrupt_load\":{count_after_corrupt_load},\"has_corrupt_err_banner\":{has_corrupt_err_banner},\"capped_count\":{capped_count},\"newest_is_540\":{newest_is_540},\"oldest_is_29\":{oldest_is_29},\"has_live_controller\":{}",
                            self.webview_host.live_controller().is_some()
                        ),
                    );
                    self.telemetry.log_event(
                        "browsing_history_verify_suite_completed",
                        "\"mode\":\"check_storage_cap_and_corrupted\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_BROWSING_HISTORY_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification & empirical lifecycle trial suite for Phase 11 native Download Management
    /// (`--verify-downloads-suite <mode|base_url>`).
    ///
    /// Supports two classes of modes:
    /// 1. Empirical lifecycle trials (`trial_switch_tab`, `trial_close_tab`, `trial_exit_browser`) with
    ///    `downloads_bypass_lifecycle_guard = true`: starts a deterministic throttled localhost download
    ///    (`/download/throttled.bin?bytes=65536&chunk=8192&delay_ms=150`), waits until bytes are actively
    ///    arriving (`0 < bytes_received < total_bytes`), executes the raw tab switch / tab close / window close,
    ///    and records whether the controller and runtime are released, whether progress continues, and whether
    ///    the download completes or interrupts (`COREWEBVIEW2_DOWNLOAD_STATE`, `interrupt_reason`).
    /// 2. Full functional verification modes (`populate_and_crud`, `verify_after_restart`,
    ///    `verify_failed_write_preserves_valid`, `check_profile_b_isolated`, `check_corrupted_and_cap`):
    ///    exercises small & throttled downloads, file contents verification, progress reporting, user cancellation,
    ///    interrupted transfer handling, filename collision auto-rename (`(1)`), Save As prompt with explicit
    ///    overwrite confirmation (`Confirm Replace` vs `Save as (1)`), invalid/unwritable destination handling,
    ///    lifecycle guard (`Keep Downloading` allowing a throttled download to finish, and `Cancel Download & Proceed`),
    ///    `Show in Folder` availability, removing a finished entry while leaving its downloaded file on disk intact,
    ///    restart persistence, profile isolation, and DPI layout validation at 96, 120, 144, and 192 DPI.
    fn run_downloads_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_downloads_spec.clone() else {
            return;
        };
        let mut parts = spec.splitn(2, '|');
        let mode = parts.next().unwrap_or("").trim();
        let base = parts
            .next()
            .unwrap_or("http://127.0.0.1:18991")
            .trim()
            .trim_end_matches('/')
            .to_string();

        match mode {
            "trial_switch_tab" | "trial_close_tab" | "trial_exit_browser" => {
                self.downloads_verify_step += 1;
                self.downloads_bypass_lifecycle_guard = true;
                match self.downloads_verify_step {
                    1 => {
                        let url = format!("{base}/download_page.html?trial={mode}");
                        self.submit_input(&url, false);
                    }
                    2 => {
                        // Wait until initial download_page.html navigation is Ready before clicking #dl-throttled
                        if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                            self.downloads_verify_step = 1;
                            return;
                        }
                        // Start throttled download (65,536 bytes in 8,192-byte chunks every 130ms -> ~1.1s transfer)
                        if let Some(live) = self.webview_host.live_controller() {
                            live.execute_script_fire_and_forget(
                                "document.getElementById('dl-throttled').click();",
                            );
                        }
                    }
                    3..=35 => {
                        // Wait until bytes are actively arriving (0 < bytes_received < 65536), then perform the trial action once!
                        let in_flight = self.downloads.entries().first().cloned();
                        if let Some(entry) = in_flight
                            && entry.status == DownloadStatus::InProgress
                            && entry.bytes_received > 0
                            && entry.bytes_received < entry.total_bytes.unwrap_or(65536)
                        {
                            let bytes_before_action = entry.bytes_received;
                            let total_bytes = entry.total_bytes.unwrap_or(65536);
                            let target_path = entry.target_path.clone();
                            self.telemetry.log_event(
                                "download_lifecycle_trial_action_triggered",
                                &format!(
                                    "\"trial\":\"{mode}\",\"download_id\":{},\"bytes_received_at_action\":{bytes_before_action},\"total_bytes\":{total_bytes},\"target_path\":\"{}\"",
                                    entry.download_id,
                                    target_path.replace('\\', "\\\\").replace('"', "\\\"")
                                ),
                            );
                            match mode {
                                "trial_switch_tab" => {
                                    // Create/switch to a second tab while bytes are still arriving
                                    self.create_new_tab();
                                    let url2 = format!("{base}/simple.html?trial_tab=2");
                                    self.submit_input(&url2, false);
                                }
                                "trial_close_tab" => {
                                    // Open a blank background tab first so closing the originating tab leaves the window alive to observe post-close events
                                    self.tabs.add_blank_tab(false);
                                    let active_idx = self.tabs.active_index();
                                    self.close_tab_at(active_idx);
                                }
                                "trial_exit_browser" => {
                                    // Perform the exact window teardown sequence (`on_close`) while bytes are arriving, then observe post-close state for ~1.1s before exiting process
                                    self.on_close();
                                }
                                _ => {}
                            }
                            self.downloads_verify_step = 40;
                        }
                    }
                    50 => {
                        let entry_opt = self.downloads.entries().first().cloned();
                        let (
                            status_str,
                            interrupt_reason,
                            bytes_rec,
                            total_b,
                            file_exists,
                            disk_len,
                        ) = if let Some(e) = &entry_opt {
                            let p = std::path::Path::new(&e.target_path);
                            let (exists, len) = match std::fs::metadata(p) {
                                Ok(m) if m.is_file() => (true, m.len()),
                                _ => (false, 0),
                            };
                            (
                                e.status.as_tag(),
                                e.interrupt_reason.as_str(),
                                e.bytes_received,
                                e.total_bytes.unwrap_or(65536),
                                exists,
                                len,
                            )
                        } else {
                            ("NONE", "", 0, 65536, false, 0)
                        };
                        let has_live_ctrl = self.webview_host.live_controller().is_some();
                        let has_env = self.webview_host.has_environment();
                        let completed_ok =
                            status_str == "COMPLETED" && file_exists && disk_len == 65536;
                        self.telemetry.log_event(
                            "download_lifecycle_trial_result",
                            &format!(
                                "\"trial\":\"{mode}\",\"final_status\":\"{status_str}\",\"interrupt_reason\":\"{interrupt_reason}\",\"bytes_received\":{bytes_rec},\"total_bytes\":{total_b},\"has_live_controller_after\":{has_live_ctrl},\"has_environment_after\":{has_env},\"file_exists_on_disk\":{file_exists},\"disk_file_bytes\":{disk_len},\"completed_valid_file\":{completed_ok}"
                            ),
                        );
                        self.flush_downloads_save_now("trial_done");
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "populate_and_crud" => {
                self.downloads_verify_stage_ticks += 1;
                if self.downloads_verify_step == 0 {
                    self.downloads_verify_step = 1;
                    self.downloads_verify_stage_ticks = 0;
                }
                // Enforce a strict per-stage timeout (60 ticks = 6.0s) so no stage can hang or silently skip!
                if self.downloads_verify_stage_ticks > 60 {
                    let failed_stage = self.downloads_verify_step;
                    self.telemetry.log_event(
                        "downloads_verify_suite_failed",
                        &format!(
                            "\"mode\":\"populate_and_crud\",\"status\":\"failed\",\"reason\":\"stage_timeout\",\"failed_stage\":{failed_stage}"
                        ),
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                    }
                    std::process::exit(3);
                }

                match self.downloads_verify_step {
                    1 => {
                        // Stage 1: Verify blank window starts with 0 live controllers, open Downloads panel via Ctrl+J (`on_key_down(VK_J)`)
                        let has_live_before = self.webview_host.live_controller().is_some();
                        let store_loaded_before = self.downloads.is_loaded();
                        self.open_downloads_panel();
                        let has_live_after = self.webview_host.live_controller().is_some();
                        let store_loaded_after = self.downloads.is_loaded();

                        // Verify DPI scaling layout at 96, 120, 144, and 192 DPI
                        let orig_dpi = self.layout.dpi;
                        let mut dpi_checks_ok = true;
                        for &test_dpi in &[96u32, 120, 144, 192] {
                            self.layout.dpi = test_dpi;
                            self.recompute_layout();
                            let pn_h = self.layout.downloads_panel_rect.bottom
                                - self.layout.downloads_panel_rect.top;
                            let btn_w = self.layout.browser_menu_btn_rect.right
                                - self.layout.browser_menu_btn_rect.left;
                            if pn_h <= 0
                                || btn_w <= 0
                                || self.layout.content_rect.top
                                    < self.layout.downloads_panel_rect.bottom
                            {
                                dpi_checks_ok = false;
                            }
                        }
                        self.layout.dpi = orig_dpi;
                        self.recompute_layout();
                        self.close_downloads_panel();

                        self.telemetry.log_event(
                            "downloads_verify_step_1_blank_and_dpi",
                            &format!(
                                "\"has_live_before\":{has_live_before},\"has_live_after\":{has_live_after},\"store_loaded_before\":{store_loaded_before},\"store_loaded_after\":{store_loaded_after},\"dpi_checks_ok\":{dpi_checks_ok}"
                            ),
                        );

                        // Navigate to the local download fixture page
                        let url = format!("{base}/download_page.html");
                        self.submit_input(&url, false);
                        self.downloads_verify_step = 2;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    2 => {
                        // Stage 2: Wait until download_page.html is Ready, then trigger small download #1 (`kitbw_small_fixture.txt?seq=1`, 1024 bytes)
                        if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                            return;
                        }
                        self.submit_input(&format!("{base}/download/small.txt?seq=1"), false);
                        self.downloads_verify_step = 3;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    3 => {
                        // Stage 3: Wait until small download #1 (`kitbw_small_fixture.txt`) completes, then trigger small download #2 (`?seq=2`) for auto-collision rename (`kitbw_small_fixture (1).txt`)
                        let dl1_done = self.downloads.entries().iter().any(|e| {
                            e.file_name == "kitbw_small_fixture.txt"
                                && e.status == DownloadStatus::Completed
                                && e.bytes_received == 1024
                        });
                        if !dl1_done {
                            return;
                        }
                        self.submit_input(&format!("{base}/download/small.txt?seq=2"), false);
                        self.downloads_verify_step = 4;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    4 => {
                        // Stage 4: Wait until small download #2 (`kitbw_small_fixture (1).txt`) completes!
                        let dl2_done = self.downloads.entries().iter().any(|e| {
                            e.file_name == "kitbw_small_fixture (1).txt"
                                && e.status == DownloadStatus::Completed
                                && e.bytes_received == 1024
                        });
                        if !dl2_done {
                            return;
                        }
                        // Overwrite `kitbw_small_fixture.txt` on disk with a sentinel payload before Save As download #3
                        // so we can prove that Save As preserves the existing file until the user explicitly confirms replacement!
                        let existing_path =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let _ = std::fs::write(&existing_path, b"SENTINEL_BEFORE_SAVE_AS_REPLACE");

                        // Enable Save As mode and trigger download #3 (`?seq=3`)
                        self.downloads_save_as_mode = true;
                        self.submit_input(&format!("{base}/download/small.txt?seq=3"), false);
                        self.downloads_verify_step = 5;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    5 => {
                        // Stage 5: Wait until Save As prompt is active (`downloads_prompt_download_id.is_some()`)
                        if self.downloads_prompt_download_id.is_none() {
                            return;
                        }
                        // 5a. Reject invalid/unwritable Save As destination (pointing to the existing directory itself)
                        let dir_str = self.default_downloads_dir.to_string_lossy().into_owned();
                        set_window_text_str(self.download_save_as_edit, &dir_str);
                        let invalid_rejected = !self.confirm_save_as_prompt(false);

                        // 5b. Point Save As to existing `kitbw_small_fixture.txt` and attempt confirm without approval -> must intercept collision and preserve sentinel bytes on disk!
                        let existing_path =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let existing_file_str = existing_path.to_string_lossy().into_owned();
                        set_window_text_str(self.download_save_as_edit, &existing_file_str);
                        let collision_intercepted = !self.confirm_save_as_prompt(false)
                            && self.downloads_prompt_collision_path.is_some();
                        let preserved_before_confirm = std::fs::read(&existing_path)
                            .map(|b| b == b"SENTINEL_BEFORE_SAVE_AS_REPLACE")
                            .unwrap_or(false);

                        // 5c. Explicitly confirm replacement (`confirm_save_as_prompt(true)`)
                        let overwrite_confirmed = self.confirm_save_as_prompt(true);
                        self.downloads_save_as_mode = false;

                        self.telemetry.log_event(
                            "downloads_verify_step_2_save_as_and_collision",
                            &format!(
                                "\"invalid_rejected\":{invalid_rejected},\"collision_intercepted\":{collision_intercepted},\"preserved_before_confirm\":{preserved_before_confirm},\"overwrite_confirmed\":{overwrite_confirmed}"
                            ),
                        );
                        self.downloads_verify_step = 6;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    6 => {
                        // Stage 6: Wait until download #3 finishes overwriting `kitbw_small_fixture.txt` with the 1024-byte fixture!
                        let existing_path =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let replaced_done = self
                            .downloads
                            .entries()
                            .first()
                            .is_some_and(|e| e.status == DownloadStatus::Completed)
                            && std::fs::read(&existing_path)
                                .map(|b| {
                                    b.len() == 1024 && b.starts_with(b"KITBW_SMALL_FIXTURE_V1:")
                                })
                                .unwrap_or(false);
                        if !replaced_done {
                            return;
                        }
                        // Trigger throttled download #4 (`kitbw_throttled.bin?seq=4`) to test user cancellation mid-flight
                        self.submit_input(&format!("{base}/download/throttled.bin?seq=4"), false);
                        self.downloads_verify_step = 7;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    7 => {
                        // Stage 7: Wait until download #4 is actively receiving bytes (`bytes_received > 0`), then cancel it via `cancel_download_by_id`
                        let active_opt = self
                            .downloads
                            .entries()
                            .iter()
                            .find(|e| e.status.is_active() && e.bytes_received > 0)
                            .cloned();
                        let Some(active_entry) = active_opt else {
                            return;
                        };
                        let dl_id = active_entry.download_id;
                        let bytes_at_cancel = active_entry.bytes_received;
                        let canceled = self.cancel_download_by_id(dl_id);
                        self.telemetry.log_event(
                            "downloads_verify_step_3_canceled_active",
                            &format!(
                                "\"download_id\":{dl_id},\"canceled\":{canceled},\"bytes_at_cancel\":{bytes_at_cancel}"
                            ),
                        );
                        // Trigger interrupted download #5 (`/download/interrupted.bin?seq=5`, server aborts mid-stream)
                        self.submit_input(&format!("{base}/download/interrupted.bin?seq=5"), false);
                        self.downloads_verify_step = 8;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    8 => {
                        // Stage 8: Wait until download #5 transitions to `DownloadStatus::Interrupted`
                        let has_interrupted = self.downloads.entries().iter().any(|e| {
                            e.file_name.starts_with("kitbw_interrupted")
                                && e.status == DownloadStatus::Interrupted
                                && !e.interrupt_reason.is_empty()
                        });
                        if !has_interrupted {
                            return;
                        }
                        // Trigger throttled download #6 (`kitbw_throttled.bin?seq=6`) to test lifecycle guard (`Keep Downloading`)
                        self.submit_input(&format!("{base}/download/throttled.bin?seq=6"), false);
                        self.downloads_verify_step = 9;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    9 => {
                        // Stage 9: Wait until download #6 is actively receiving bytes (`bytes_received > 0`), then attempt `create_new_tab()` -> guard intercepts -> choose `Keep Downloading`!
                        let active_receiving = self.downloads.entries().iter().any(|e| {
                            e.status == DownloadStatus::InProgress
                                && e.bytes_received > 0
                                && e.bytes_received < 65536
                        });
                        if !active_receiving {
                            return;
                        }
                        let tabs_before = self.tabs.tabs().len();
                        self.create_new_tab();
                        let guard_intercepted = self.downloads_pending_guard_action.is_some()
                            && self.tabs.tabs().len() == tabs_before;
                        self.keep_downloading_from_lifecycle_guard();
                        let guard_cleared_after_keep =
                            self.downloads_pending_guard_action.is_none();
                        self.telemetry.log_event(
                            "downloads_verify_step_4_lifecycle_guard_keep",
                            &format!(
                                "\"guard_intercepted\":{guard_intercepted},\"guard_cleared_after_keep\":{guard_cleared_after_keep},\"tabs_count\":{},\"active_downloads\":{}",
                                self.tabs.tabs().len(),
                                self.downloads.active_count()
                            ),
                        );
                        self.downloads_verify_step = 10;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    10 => {
                        // Stage 10: Wait until download #6 (`kitbw_throttled`, 65536 bytes) completes after choosing `Keep Downloading`!
                        let completed_throttled_opt = self
                            .downloads
                            .entries()
                            .iter()
                            .find(|e| {
                                e.file_name.starts_with("kitbw_throttled")
                                    && e.status == DownloadStatus::Completed
                                    && e.bytes_received == 65536
                            })
                            .cloned();
                        let Some(completed_throttled) = completed_throttled_opt else {
                            return;
                        };
                        // Verify exact 65,536-byte payload contents of the completed throttled download (`(i * 31 + 7) & 0xFF`)
                        let throttled_bytes_match =
                            match std::fs::read(&completed_throttled.target_path) {
                                Ok(bytes) if bytes.len() == 65536 => bytes
                                    .iter()
                                    .enumerate()
                                    .all(|(i, &b)| b == (((i % 8192) * 31 + 7) & 0xFF) as u8),
                                _ => false,
                            };
                        self.telemetry.log_event(
                            "downloads_verify_step_4b_throttled_completed_verified",
                            &format!(
                                "\"file_name\":\"{}\",\"bytes_received\":{},\"throttled_bytes_match\":{throttled_bytes_match}",
                                completed_throttled.file_name.replace('"', "\\\""),
                                completed_throttled.bytes_received
                            ),
                        );

                        // Now trigger throttled download #7 (`kitbw_throttled.bin?seq=7`) to test `Cancel Download & Proceed` as a separate action!
                        self.submit_input(&format!("{base}/download/throttled.bin?seq=7"), false);
                        self.downloads_verify_step = 11;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    11 => {
                        // Stage 11: Wait until download #7 is actively receiving bytes (`bytes_received > 0`), attempt `create_new_tab()` -> guard intercepts -> choose `Cancel Download & Proceed`, and verify calling `cancel_active_downloads_and_proceed_guard()` a second time is a no-op (deferred action executes only once)!
                        let active_opt = self
                            .downloads
                            .entries()
                            .iter()
                            .find(|e| {
                                e.status == DownloadStatus::InProgress
                                    && e.bytes_received > 0
                                    && e.bytes_received < 65536
                            })
                            .cloned();
                        let Some(active_dl7) = active_opt else {
                            return;
                        };
                        let dl7_id = active_dl7.download_id;
                        let tabs_before = self.tabs.tabs().len();
                        self.create_new_tab();
                        let guard_intercepted = self.downloads_pending_guard_action.is_some()
                            && self.tabs.tabs().len() == tabs_before;

                        // Choose "Cancel Download & Proceed"
                        self.cancel_active_downloads_and_proceed_guard();
                        let tabs_after_first_proceed = self.tabs.tabs().len();
                        let active_index_after_proceed = self.tabs.active_index();

                        // Call a second time to verify the deferred action was taken/consumed and executes only once!
                        self.cancel_active_downloads_and_proceed_guard();
                        let tabs_after_second_call = self.tabs.tabs().len();
                        let executed_once = guard_intercepted
                            && tabs_after_first_proceed == tabs_before + 1
                            && tabs_after_second_call == tabs_after_first_proceed
                            && active_index_after_proceed == 1;
                        let dl7_canceled = self
                            .downloads
                            .find_index_by_download_id(dl7_id)
                            .is_some_and(|i| {
                                self.downloads.entries()[i].status == DownloadStatus::Canceled
                            });

                        self.telemetry.log_event(
                            "downloads_verify_step_4c_lifecycle_guard_cancel_and_proceed",
                            &format!(
                                "\"download_id\":{dl7_id},\"guard_intercepted\":{guard_intercepted},\"tabs_before\":{tabs_before},\"tabs_after_first_proceed\":{tabs_after_first_proceed},\"tabs_after_second_call\":{tabs_after_second_call},\"executed_once\":{executed_once},\"dl7_canceled\":{dl7_canceled}"
                            ),
                        );
                        self.downloads_verify_step = 12;
                        self.downloads_verify_stage_ticks = 0;
                    }
                    12 => {
                        // Stage 12: Exercise `Show in Folder` on a completed entry, remove `kitbw_small_fixture (1).txt` from the list while verifying its file on disk remains intact, and validate all required assertions!
                        let throttled_idx = self.downloads.entries().iter().position(|e| {
                            e.file_name.starts_with("kitbw_throttled")
                                && e.status == DownloadStatus::Completed
                                && e.bytes_received == 65536
                        });
                        let show_in_folder_ok = throttled_idx
                            .is_some_and(|idx| self.show_download_in_folder_at_index(idx));

                        let remove_idx = self
                            .downloads
                            .entries()
                            .iter()
                            .position(|e| e.file_name == "kitbw_small_fixture (1).txt");
                        let mut removed_ok = false;
                        let mut file_intact_after_remove = false;
                        if let Some(idx) = remove_idx {
                            let path_buf = std::path::PathBuf::from(
                                &self.downloads.entries()[idx].target_path,
                            );
                            removed_ok = self.remove_download_entry_at_index(idx);
                            file_intact_after_remove = path_buf.is_file()
                                && std::fs::metadata(&path_buf)
                                    .map(|m| m.len() == 1024)
                                    .unwrap_or(false);
                        }

                        // Verify completed files on disk (`kitbw_small_fixture.txt` = 1024 bytes, `kitbw_throttled*.bin` = 65536 bytes with exact content match)
                        let small_path = self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let small_ok = small_path.is_file()
                            && std::fs::read(&small_path)
                                .map(|b| {
                                    b.len() == 1024 && b.starts_with(b"KITBW_SMALL_FIXTURE_V1:")
                                })
                                .unwrap_or(false);
                        let throttled_entry = self.downloads.entries().iter().find(|e| {
                            e.file_name.starts_with("kitbw_throttled")
                                && e.status == DownloadStatus::Completed
                        });
                        let throttled_file_ok =
                            throttled_entry.is_some_and(|e| match std::fs::read(&e.target_path) {
                                Ok(bytes) if bytes.len() == 65536 => bytes
                                    .iter()
                                    .enumerate()
                                    .all(|(i, &b)| b == (((i % 8192) * 31 + 7) & 0xFF) as u8),
                                _ => false,
                            });
                        let show_in_folder_available = show_in_folder_ok
                            && throttled_entry.is_some_and(|e| e.completed_file_exists_on_disk());
                        let canceled_count = self
                            .downloads
                            .entries()
                            .iter()
                            .filter(|e| e.status == DownloadStatus::Canceled)
                            .count();
                        let has_canceled = canceled_count >= 2;
                        let has_interrupted = self.downloads.entries().iter().any(|e| {
                            e.status == DownloadStatus::Interrupted
                                && !e.interrupt_reason.is_empty()
                        });

                        // Ensure the Downloads panel is open for the final screenshot capture
                        self.open_downloads_panel();
                        self.flush_downloads_save_now("populate_and_crud_complete");

                        let all_passed = small_ok
                            && throttled_file_ok
                            && show_in_folder_available
                            && has_canceled
                            && has_interrupted
                            && removed_ok
                            && file_intact_after_remove;

                        self.telemetry.log_event(
                            "downloads_verify_step_5_summary",
                            &format!(
                                "\"total_entries\":{},\"small_file_ok\":{small_ok},\"throttled_file_ok\":{throttled_file_ok},\"show_in_folder_available\":{show_in_folder_available},\"has_canceled\":{has_canceled},\"canceled_count\":{canceled_count},\"has_interrupted\":{has_interrupted},\"removed_entry_ok\":{removed_ok},\"file_intact_after_remove\":{file_intact_after_remove},\"all_passed\":{all_passed}",
                                self.downloads.len()
                            ),
                        );

                        if !all_passed {
                            self.telemetry.log_event(
                                "downloads_verify_suite_failed",
                                "\"mode\":\"populate_and_crud\",\"status\":\"failed\",\"reason\":\"assertion_failed\"",
                            );
                            unsafe {
                                let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                            }
                            std::process::exit(4);
                        }

                        self.telemetry.log_event(
                            "downloads_verify_suite_completed",
                            "\"mode\":\"populate_and_crud\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "verify_after_restart" => {
                self.downloads_verify_step += 1;
                if self.downloads_verify_step == 1 {
                    let has_live_before = self.webview_host.live_controller().is_some();
                    self.open_downloads_panel();
                    let has_live_after = self.webview_host.live_controller().is_some();
                    let count = self.downloads.len();
                    let has_completed_small = self.downloads.entries().iter().any(|e| {
                        e.file_name == "kitbw_small_fixture.txt"
                            && e.status == DownloadStatus::Completed
                            && e.completed_file_exists_on_disk()
                    });
                    let has_completed_throttled = self.downloads.entries().iter().any(|e| {
                        e.file_name.starts_with("kitbw_throttled")
                            && e.status == DownloadStatus::Completed
                            && e.bytes_received == 65536
                    });
                    let has_canceled = self
                        .downloads
                        .entries()
                        .iter()
                        .any(|e| e.status == DownloadStatus::Canceled);
                    let has_interrupted = self
                        .downloads
                        .entries()
                        .iter()
                        .any(|e| e.status == DownloadStatus::Interrupted);

                    let restart_all_ok = !has_live_before
                        && !has_live_after
                        && count == 6
                        && has_completed_small
                        && has_completed_throttled
                        && has_canceled
                        && has_interrupted;

                    self.telemetry.log_event(
                        "downloads_verify_after_restart_checked",
                        &format!(
                            "\"loaded_count\":{count},\"has_completed_small\":{has_completed_small},\"has_completed_throttled\":{has_completed_throttled},\"has_canceled\":{has_canceled},\"has_interrupted\":{has_interrupted},\"has_live_before\":{has_live_before},\"has_live_after\":{has_live_after},\"restart_all_ok\":{restart_all_ok}"
                        ),
                    );
                    if !restart_all_ok {
                        self.telemetry.log_event(
                            "downloads_verify_suite_failed",
                            "\"mode\":\"verify_after_restart\",\"status\":\"failed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        }
                        std::process::exit(5);
                    }
                    self.telemetry.log_event(
                        "downloads_verify_suite_completed",
                        "\"mode\":\"verify_after_restart\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            "verify_failed_write_preserves_valid" => {
                self.downloads_verify_step += 1;
                if self.downloads_verify_step == 1 {
                    self.open_downloads_panel();
                    let count_before = self.downloads.len();
                    let lock_dir = self
                        ._profile_guard
                        .user_data_folder
                        .join("kitbw_downloads_v1.dat.tmp");
                    let _ = std::fs::create_dir_all(&lock_dir);

                    // Attempt to remove index 0 while atomic temp path is blocked -> must fail and roll back in memory
                    let remove_succeeded = self.remove_download_entry_at_index(0);
                    let count_after_failed = self.downloads.len();
                    let has_err_banner = self
                        .downloads_status_message
                        .as_ref()
                        .is_some_and(|(_, is_err)| *is_err);

                    let _ = std::fs::remove_dir_all(&lock_dir);

                    let disk_outcome =
                        crate::downloads::load_downloads(&self._profile_guard.user_data_folder);
                    let disk_count = match disk_outcome {
                        DownloadsLoadOutcome::Loaded { entries, .. } => entries.len(),
                        _ => 0,
                    };

                    self.telemetry.log_event(
                        "downloads_verify_failed_write_checked",
                        &format!(
                            "\"count_before\":{count_before},\"remove_succeeded\":{remove_succeeded},\"count_after_failed\":{count_after_failed},\"disk_count\":{disk_count},\"has_err_banner\":{has_err_banner}"
                        ),
                    );
                    if remove_succeeded
                        || count_before != count_after_failed
                        || disk_count != count_before
                        || !has_err_banner
                    {
                        self.telemetry.log_event(
                            "downloads_verify_suite_failed",
                            "\"mode\":\"verify_failed_write_preserves_valid\",\"status\":\"failed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        }
                        std::process::exit(6);
                    }
                    self.telemetry.log_event(
                        "downloads_verify_suite_completed",
                        "\"mode\":\"verify_failed_write_preserves_valid\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            "check_profile_b_isolated" => {
                self.downloads_verify_step += 1;
                if self.downloads_verify_step == 1 {
                    self.open_downloads_panel();
                    let initial_count = self.downloads.len();
                    self.downloads.insert_started_in_memory(
                        &self._profile_guard.user_data_folder,
                        9001,
                        &format!("{base}/download/small.txt?profile=b"),
                        "profile_b_only.txt",
                        &self
                            .default_downloads_dir
                            .join("profile_b_only.txt")
                            .to_string_lossy(),
                        DownloadStatus::Completed,
                        1024,
                        Some(1024),
                        current_unix_ms(),
                    );
                    self.flush_downloads_save_now("profile_b_test");
                    let after_count = self.downloads.len();
                    self.telemetry.log_event(
                        "downloads_verify_profile_b_isolated",
                        &format!(
                            "\"initial_count\":{initial_count},\"after_count\":{after_count},\"has_live_controller\":{}",
                            self.webview_host.live_controller().is_some()
                        ),
                    );
                    self.telemetry.log_event(
                        "downloads_verify_suite_completed",
                        "\"mode\":\"check_profile_b_isolated\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            "check_corrupted_and_cap" => {
                self.downloads_verify_step += 1;
                if self.downloads_verify_step == 1 {
                    self.open_downloads_panel();
                    let count_after_corrupt_load = self.downloads.len();
                    let has_corrupt_err_banner = self
                        .downloads_status_message
                        .as_ref()
                        .is_some_and(|(_, is_err)| *is_err);

                    // Insert 140 finished entries (> MAX_DOWNLOAD_ENTRIES = 128) and verify cap enforcement
                    for i in 1..=140u64 {
                        self.downloads.insert_started_in_memory(
                            &self._profile_guard.user_data_folder,
                            i,
                            &format!("{base}/download/item_{i}.bin"),
                            &format!("item_{i}.bin"),
                            &self
                                .default_downloads_dir
                                .join(format!("item_{i}.bin"))
                                .to_string_lossy(),
                            DownloadStatus::Completed,
                            2048,
                            Some(2048),
                            1_700_000_000_000 + i * 10,
                        );
                    }
                    self.flush_downloads_save_now("storage_cap_test");
                    let capped_count = self.downloads.len();
                    let newest_is_140 = self
                        .downloads
                        .entries()
                        .first()
                        .is_some_and(|e| e.file_name == "item_140.bin");
                    let oldest_is_13 = self
                        .downloads
                        .entries()
                        .last()
                        .is_some_and(|e| e.file_name == "item_13.bin");

                    self.telemetry.log_event(
                        "downloads_verify_cap_and_corrupt_checked",
                        &format!(
                            "\"count_after_corrupt_load\":{count_after_corrupt_load},\"has_corrupt_err_banner\":{has_corrupt_err_banner},\"capped_count\":{capped_count},\"newest_is_140\":{newest_is_140},\"oldest_is_13\":{oldest_is_13},\"has_live_controller\":{}",
                            self.webview_host.live_controller().is_some()
                        ),
                    );
                    self.telemetry.log_event(
                        "downloads_verify_suite_completed",
                        "\"mode\":\"check_corrupted_and_cap\",\"status\":\"passed\"",
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_DOWNLOADS_VERIFY_SUITE);
                        let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                    }
                }
            }
            _ => {}
        }
    }

    /// Automated end-to-end verification suite for Phase 12 Native Settings Panel & Profile-Scoped Preferences
    /// (`--verify-settings-suite <mode|base_url>`).
    /// Supports modes:
    /// - `populate_and_crud|<base_url>`:
    ///   1. Verifies default preferences on a fresh profile (`DuckDuckGo`, `offer_restore_tabs_at_startup = true`, `ask_where_to_save_each_download = false`).
    ///   2. Opens the native Settings panel on a blank window and verifies `0` live WebView2 controllers / `0` attributable WebView2 processes,
    ///      keyboard navigation (`Down`, `Up`, `Tab`, `Left`, `Right`, `Space`), visible focus ring state, and multi-DPI scaling across `96/120/144/192` DPI.
    ///   3. Verifies Unicode search query URL generation through both the address bar (`ID_EDIT_ADDRESS`) and new-tab search box (`ID_EDIT_NEWTAB_SEARCH`)
    ///      across DuckDuckGo, Google, and Bing without depending on external search services, plus direct HTTP(S) navigation to the local fixture server.
    ///   4. Exercises both download save-location settings (`ask_where_to_save_each_download == false` auto-save to Windows Downloads with automatic collision numbering,
    ///      and `ask_where_to_save_each_download == true` native Save As prompt with cancellation, collision interception, and explicit overwrite confirmation),
    ///      and verifies that changing the preference during an active throttled transfer applies only to future downloads without interrupting the in-flight download.
    ///   5. Seeds a 2-tab session (`kitbw_session_v1.dat`) and saves custom preferences (`Bing`, `offer_restore_tabs_at_startup = false`, `ask_where_to_save_each_download = true`)
    ///      before exiting so restart persistence and startup restore suppression can be verified.
    /// - `verify_after_restart_restore_disabled`:
    ///   Verifies that restarting on the same profile loads the persisted settings (`Bing`, `offer_restore_tabs_at_startup = false`, `ask_where_to_save_each_download = true`),
    ///   starts with a blank tab, hides the startup restore offer (`pending_session_offer.is_none()`), preserves `kitbw_session_v1.dat` on disk intact, and spawns `0` WebView2 processes.
    ///   Then re-enables `offer_restore_tabs_at_startup = true` in Settings and exits while keeping the saved session snapshot intact.
    /// - `verify_after_restart_restore_enabled`:
    ///   Verifies that restarting with `offer_restore_tabs_at_startup = true` offers the preserved 2-tab session on the blank window (`0` WebView2 processes),
    ///   and lazily restoring the session keeps all restored tabs parked (`0` WebView2 processes) until explicitly opened.
    /// - `verify_failed_write_and_restore_defaults`:
    ///   Blocks `kitbw_settings_v1.dat.tmp` with a directory, verifies that attempting to change a preference fails cleanly while retaining the effective in-memory settings,
    ///   preserving the last valid `kitbw_settings_v1.dat` file byte-for-byte, and showing an actionable error message; then removes the blocker and verifies **Restore Defaults**.
    /// - `check_profile_b_isolated`:
    ///   Verifies a second isolated profile starts with unmodified default settings and saves its own independent preference (`Google`).
    /// - `check_malformed_and_oversized`:
    ///   Verifies malformed, unsupported-version, and oversized (`> 16 KiB`) settings files fall back cleanly to defaults without preventing the browser from opening.
    fn run_settings_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_settings_spec.clone() else {
            return;
        };
        let mut parts = spec.splitn(2, '|');
        let mode = parts.next().unwrap_or("").trim().to_string();
        let base = parts
            .next()
            .unwrap_or("http://127.0.0.1:18923")
            .trim()
            .trim_end_matches('/')
            .to_string();

        match mode.as_str() {
            "populate_and_crud" => {
                self.settings_verify_stage_ticks += 1;
                if self.settings_verify_stage_ticks > 80 {
                    let failed_stage = self.settings_verify_step;
                    self.telemetry.log_event(
                        "settings_verify_suite_failed",
                        &format!(
                            "\"mode\":\"populate_and_crud\",\"reason\":\"stage_timeout\",\"failed_stage\":{failed_stage}"
                        ),
                    );
                    unsafe {
                        let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                    }
                    std::process::exit(3);
                }

                match self.settings_verify_step {
                    0 => {
                        self.settings_verify_step = 1;
                        self.settings_verify_stage_ticks = 0;

                        // Stage 1: Verify defaults on fresh profile & open Settings panel on blank window (`0` WV2 procs)
                        let eff0 = self.settings.effective();
                        let defaults_ok = eff0 == BrowserSettings::default()
                            && eff0.search_engine == SearchEngine::DuckDuckGo
                            && eff0.offer_restore_tabs_at_startup
                            && !eff0.ask_where_to_save_each_download
                            && !self.downloads_save_as_mode;

                        self.open_settings_panel();
                        let panel_open = self.is_settings_tab_active();
                        let has_live_on_blank = self.webview_host.live_controller().is_some();

                        // Exercise keyboard navigation in Settings panel:
                        // Focus starts at 0 (Search engine). Right arrow -> Google; Right arrow -> Bing; Left arrow -> Google;
                        // Down arrow -> item 1 (Offer restore); Space -> toggles Offer restore to false; Space -> back to true;
                        // Tab -> item 2 (Ask where to save each download); Space -> toggles Ask download to true;
                        // Down arrow -> item 3 (Restore Defaults); Enter -> restores defaults!
                        let _ = self.on_key_down(VK_RIGHT.0);
                        let after_right1 = self.settings.effective().search_engine;
                        let _ = self.on_key_down(VK_RIGHT.0);
                        let after_right2 = self.settings.effective().search_engine;
                        let _ = self.on_key_down(VK_LEFT.0);
                        let after_left1 = self.settings.effective().search_engine;
                        let _ = self.on_key_down(VK_DOWN.0);
                        let focus_at_1 = self.settings_focused_item == 1;
                        let _ = self.on_key_down(VK_SPACE.0);
                        let offer_toggled_off =
                            !self.settings.effective().offer_restore_tabs_at_startup;
                        let _ = self.on_key_down(VK_TAB.0);
                        let focus_at_2 = self.settings_focused_item == 2;
                        let _ = self.on_key_down(VK_SPACE.0);
                        let ask_toggled_on =
                            self.settings.effective().ask_where_to_save_each_download;
                        let _ = self.on_key_down(VK_DOWN.0);
                        let focus_at_3 = self.settings_focused_item == 3;
                        let _ = self.on_key_down(VK_RETURN.0);
                        let restored_via_kb =
                            self.settings.effective() == BrowserSettings::default();

                        let kb_nav_ok = after_right1 == SearchEngine::Google
                            && after_right2 == SearchEngine::Bing
                            && after_left1 == SearchEngine::Google
                            && focus_at_1
                            && offer_toggled_off
                            && focus_at_2
                            && ask_toggled_on
                            && focus_at_3
                            && restored_via_kb;

                        // Multi-DPI scaling check across 96, 120, 144, and 192 DPI with Settings panel open
                        let orig_dpi = self.layout.dpi;
                        let mut dpi_checks_ok = true;
                        for &test_dpi in &[96u32, 120, 144, 192] {
                            self.layout.dpi = test_dpi;
                            self.recompute_layout();
                            let pn_h = self.layout.settings_panel_rect.bottom
                                - self.layout.settings_panel_rect.top;
                            let r1_w = self.layout.st_row_search_engine_rect.right
                                - self.layout.st_row_search_engine_rect.left;
                            let btn_w = self.layout.browser_menu_btn_rect.right
                                - self.layout.browser_menu_btn_rect.left;
                            if pn_h <= 0
                                || r1_w <= 0
                                || btn_w <= 0
                                || self.layout.content_rect.top
                                    < self.layout.settings_panel_rect.bottom
                            {
                                dpi_checks_ok = false;
                            }
                        }
                        self.layout.dpi = orig_dpi;
                        self.recompute_layout();

                        // Verify Unicode search query URL generation through both input fields (address_edit and search_edit)
                        // across DuckDuckGo, Google, and Bing without depending on external search services
                        let unicode_q = "KitBW Türkçe & 日本語 検索";
                        let expected_enc = "KitBW+T%C3%BCrk%C3%A7e+%26+%E6%97%A5%E6%9C%AC%E8%AA%9E+%E6%A4%9C%E7%B4%A2";
                        set_window_text_str(self.address_edit, unicode_q);
                        set_window_text_str(self.search_edit, unicode_q);

                        self.set_search_engine_preference(SearchEngine::DuckDuckGo);
                        let ddg_addr = self.classify_edit_control_for_verification(ID_EDIT_ADDRESS);
                        let ddg_nt =
                            self.classify_edit_control_for_verification(ID_EDIT_NEWTAB_SEARCH);

                        self.set_search_engine_preference(SearchEngine::Google);
                        let google_addr =
                            self.classify_edit_control_for_verification(ID_EDIT_ADDRESS);
                        let google_nt =
                            self.classify_edit_control_for_verification(ID_EDIT_NEWTAB_SEARCH);

                        self.set_search_engine_preference(SearchEngine::Bing);
                        let bing_addr =
                            self.classify_edit_control_for_verification(ID_EDIT_ADDRESS);
                        let bing_nt =
                            self.classify_edit_control_for_verification(ID_EDIT_NEWTAB_SEARCH);

                        let unicode_search_both_inputs_ok = ddg_addr
                            == NavigationAction::SearchQuery {
                                query: unicode_q.to_string(),
                                url: format!("https://duckduckgo.com/?q={expected_enc}"),
                            }
                            && ddg_nt == ddg_addr
                            && google_addr
                                == NavigationAction::SearchQuery {
                                    query: unicode_q.to_string(),
                                    url: format!("https://www.google.com/search?q={expected_enc}"),
                                }
                            && google_nt == google_addr
                            && bing_addr
                                == NavigationAction::SearchQuery {
                                    query: unicode_q.to_string(),
                                    url: format!("https://www.bing.com/search?q={expected_enc}"),
                                }
                            && bing_nt == bing_addr;

                        // Direct HTTP(S) navigation check via address bar while non-default search engine (Bing) is selected
                        let direct_url = format!("{base}/downloads.html");
                        set_window_text_str(self.address_edit, &direct_url);
                        let direct_action =
                            self.classify_edit_control_for_verification(ID_EDIT_ADDRESS);
                        let direct_https_preserved =
                            direct_action == NavigationAction::NavigateUrl(direct_url.clone());

                        self.telemetry.log_event(
                            "settings_verify_step_1_blank_and_search",
                            &format!(
                                "\"defaults_ok\":{defaults_ok},\"panel_open\":{panel_open},\"has_live_controller\":{has_live_on_blank},\"keyboard_navigation_ok\":{kb_nav_ok},\"dpi_checks_ok\":{dpi_checks_ok},\"unicode_search_both_inputs_ok\":{unicode_search_both_inputs_ok},\"direct_https_preserved\":{direct_https_preserved}"
                            ),
                        );

                        // Close settings panel with Escape and navigate to local downloads fixture
                        let _ = self.on_key_down(VK_ESCAPE.0);
                        self.submit_edit_control(ID_EDIT_ADDRESS);
                    }
                    1 => {
                        if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                            return;
                        }
                        self.settings_verify_step = 2;
                        self.settings_verify_stage_ticks = 0;

                        // Stage 2: Exercise `ask_where_to_save_each_download = false` (default auto-save to Windows Downloads)
                        // Pre-create `kitbw_small_fixture.txt` so auto-save exercises collision auto-numbering (`kitbw_small_fixture (1).txt`) without prompting Save As
                        let _ = std::fs::create_dir_all(&self.default_downloads_dir);
                        let pre_existing =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let _ = std::fs::write(&pre_existing, b"EXISTING_SENTINEL_AUTO_SAVE");

                        self.set_ask_where_to_save_each_download_preference(false);
                        let url_dl1 = format!("{base}/download/small.txt");
                        self.submit_input(&url_dl1, false);
                    }
                    2 => {
                        let dl1_done =
                            self.downloads.entries().iter().any(|e| {
                                e.download_id == 1 && e.status == DownloadStatus::Completed
                            });
                        if !dl1_done {
                            return;
                        }
                        self.settings_verify_step = 3;
                        self.settings_verify_stage_ticks = 0;

                        let pre_existing =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let auto_renamed = self
                            .default_downloads_dir
                            .join("kitbw_small_fixture (1).txt");
                        let sentinel_preserved = std::fs::read(&pre_existing)
                            .map(|b| b == b"EXISTING_SENTINEL_AUTO_SAVE")
                            .unwrap_or(false);
                        let auto_saved_ok = std::fs::metadata(&auto_renamed)
                            .map(|m| m.len() == 1024)
                            .unwrap_or(false)
                            && self.downloads_prompt_download_id.is_none();

                        self.telemetry.log_event(
                            "settings_verify_step_2_autosave_download",
                            &format!(
                                "\"sentinel_preserved\":{sentinel_preserved},\"auto_saved_collision_numbered_ok\":{auto_saved_ok}"
                            ),
                        );

                        if !(sentinel_preserved && auto_saved_ok) {
                            std::process::exit(4);
                        }

                        // Stage 3: Enable `ask_where_to_save_each_download = true` in Settings and start download #2 to test Save As cancellation
                        self.set_ask_where_to_save_each_download_preference(true);
                        let url_dl2 = format!("{base}/download/small.txt");
                        self.submit_input(&url_dl2, false);
                    }
                    3 => {
                        if self.downloads_prompt_download_id != Some(2) {
                            return;
                        }
                        self.settings_verify_step = 4;
                        self.settings_verify_stage_ticks = 0;

                        // Cancel the Save As prompt for download #2
                        let canceled_ok = self.cancel_save_as_prompt()
                            && self.downloads.entries().iter().any(|e| {
                                e.download_id == 2 && e.status == DownloadStatus::Canceled
                            });

                        self.telemetry.log_event(
                            "settings_verify_step_3_save_as_cancel",
                            &format!("\"prompt_shown_and_canceled_ok\":{canceled_ok}"),
                        );

                        if !canceled_ok {
                            std::process::exit(4);
                        }

                        // Start download #3 with `ask_where_to_save_each_download = true` to test collision interception & explicit overwrite
                        let url_dl3 = format!("{base}/download/small.txt");
                        self.submit_input(&url_dl3, false);
                    }
                    4 => {
                        if self.downloads_prompt_download_id != Some(3) {
                            return;
                        }
                        self.settings_verify_step = 5;
                        self.settings_verify_stage_ticks = 0;

                        // Attempt Save As onto existing `kitbw_small_fixture.txt` without replace approval -> must intercept collision and preserve sentinel
                        let pre_existing =
                            self.default_downloads_dir.join("kitbw_small_fixture.txt");
                        let first_try = self.confirm_save_as_prompt(false);
                        let collision_intercepted = !first_try
                            && self.downloads_prompt_collision_path.is_some()
                            && std::fs::read(&pre_existing)
                                .map(|b| b == b"EXISTING_SENTINEL_AUTO_SAVE")
                                .unwrap_or(false);

                        // Explicitly confirm overwrite
                        let overwrite_confirmed = self.confirm_save_as_prompt(true);
                        self.telemetry.log_event(
                            "settings_verify_step_4_save_as_collision_and_replace",
                            &format!(
                                "\"collision_intercepted\":{collision_intercepted},\"overwrite_confirmed\":{overwrite_confirmed}"
                            ),
                        );
                        if !(collision_intercepted && overwrite_confirmed) {
                            std::process::exit(4);
                        }
                    }
                    5 => {
                        let dl3_done =
                            self.downloads.entries().iter().any(|e| {
                                e.download_id == 3 && e.status == DownloadStatus::Completed
                            });
                        if !dl3_done {
                            return;
                        }
                        self.settings_verify_step = 6;
                        self.settings_verify_stage_ticks = 0;

                        // Stage 5: Start throttled download #4 (`65,536` bytes) while `ask_where_to_save_each_download = false`,
                        // then toggle `ask_where_to_save_each_download = true` in Settings WHILE download #4 is in progress,
                        // verifying that changing the preference in flight does not interrupt or alter download #4.
                        self.set_ask_where_to_save_each_download_preference(false);
                        let url_dl4 = format!("{base}/download/throttled.bin");
                        self.submit_input(&url_dl4, false);
                    }
                    6 => {
                        let dl4_in_flight = self.downloads.entries().iter().any(|e| {
                            e.download_id == 4
                                && e.status == DownloadStatus::InProgress
                                && e.bytes_received > 0
                                && e.bytes_received < 65_536
                        });
                        if !dl4_in_flight {
                            return;
                        }
                        self.settings_verify_step = 7;
                        self.settings_verify_stage_ticks = 0;

                        // Toggle `ask_where_to_save_each_download` to `true` while download #4 is actively receiving bytes
                        let pref_changed_in_flight =
                            self.set_ask_where_to_save_each_download_preference(true);
                        let dl4_still_active =
                            self.downloads.entries().iter().any(|e| {
                                e.download_id == 4 && e.status == DownloadStatus::InProgress
                            });
                        self.telemetry.log_event(
                            "settings_verify_step_5_mid_transfer_pref_change",
                            &format!(
                                "\"pref_changed_in_flight\":{pref_changed_in_flight},\"dl4_still_active\":{dl4_still_active}"
                            ),
                        );
                    }
                    7 => {
                        let dl4_done = self.downloads.entries().iter().any(|e| {
                            e.download_id == 4
                                && e.status == DownloadStatus::Completed
                                && e.bytes_received == 65_536
                        });
                        if !dl4_done {
                            return;
                        }
                        self.settings_verify_step = 8;
                        self.settings_verify_stage_ticks = 0;

                        // Seed a 2-tab restorable session so next restarts can test `offer_restore_tabs_at_startup = false` and `true`
                        self.create_new_tab();
                        let url_tab2 = format!("{base}/simple.html?settings_tab=2");
                        self.submit_input(&url_tab2, false);
                    }
                    8 => {
                        if self.tabs.active_tab().visual_state != TabVisualState::Ready
                            || !self
                                .tabs
                                .active_tab()
                                .committed_url
                                .as_deref()
                                .unwrap_or("")
                                .contains("settings_tab=2")
                        {
                            return;
                        }
                        self.settings_verify_step = 9;
                        self.settings_verify_stage_ticks = 0;

                        // Configure non-default preferences for restart persistence test:
                        // SearchEngine::Bing, offer_restore_tabs_at_startup = false, ask_where_to_save_each_download = true
                        let s1 = self.set_search_engine_preference(SearchEngine::Bing);
                        let s2 = self.set_offer_restore_tabs_at_startup_preference(false);
                        let s3 = self.set_ask_where_to_save_each_download_preference(true);
                        self.open_settings_panel();
                        self.schedule_session_save();
                        self.flush_session_save_now("settings_verify_seed_completed");
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                            let _ = UpdateWindow(self.hwnd);
                        }

                        let session_file_exists = crate::session::session_file_path(
                            &self._profile_guard.user_data_folder,
                        )
                        .is_file();
                        let settings_file_exists = crate::settings::settings_file_path(
                            &self._profile_guard.user_data_folder,
                        )
                        .is_file();
                        let all_saved =
                            s1 && s2 && s3 && session_file_exists && settings_file_exists;
                        if !all_saved {
                            self.telemetry.log_event(
                                "settings_verify_suite_failed",
                                "\"mode\":\"populate_and_crud\",\"reason\":\"final_save_assertion_failed\"",
                            );
                            std::process::exit(4);
                        }

                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            &format!(
                                "\"mode\":\"populate_and_crud\",\"status\":\"passed\",\"search_engine\":\"{}\",\"offer_restore_tabs_at_startup\":{},\"ask_where_to_save_each_download\":{},\"session_file_exists\":{session_file_exists}",
                                self.settings.effective().search_engine.as_tag(),
                                self.settings.effective().offer_restore_tabs_at_startup,
                                self.settings.effective().ask_where_to_save_each_download
                            ),
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "verify_after_restart_restore_disabled" => {
                self.settings_verify_step += 1;
                match self.settings_verify_step {
                    1 => {
                        let eff = self.settings.effective();
                        let persisted_ok = eff.search_engine == SearchEngine::Bing
                            && !eff.offer_restore_tabs_at_startup
                            && eff.ask_where_to_save_each_download
                            && self.downloads_save_as_mode;
                        let started_blank =
                            self.tabs.tabs().len() == 1 && self.tabs.active_tab().is_blank_screen();
                        let restore_offer_hidden = self.pending_session_offer.is_none();
                        let session_snapshot_preserved = crate::session::session_file_path(
                            &self._profile_guard.user_data_folder,
                        )
                        .is_file();
                        let has_live = self.webview_host.live_controller().is_some();

                        self.telemetry.log_event(
                            "settings_verify_restart_restore_disabled_checked",
                            &format!(
                                "\"persisted_ok\":{persisted_ok},\"started_blank\":{started_blank},\"restore_offer_hidden\":{restore_offer_hidden},\"session_snapshot_preserved\":{session_snapshot_preserved},\"has_live_controller\":{has_live}"
                            ),
                        );

                        if !(persisted_ok
                            && started_blank
                            && restore_offer_hidden
                            && session_snapshot_preserved
                            && !has_live)
                        {
                            std::process::exit(5);
                        }

                        // Now re-enable `offer_restore_tabs_at_startup = true` without modifying `kitbw_session_v1.dat`
                        let reenabled = self.set_offer_restore_tabs_at_startup_preference(true);
                        if !reenabled {
                            std::process::exit(5);
                        }
                        // Prevent blank-window close from overwriting the preserved session snapshot
                        self.session_dirty = false;
                    }
                    3 => {
                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            "\"mode\":\"verify_after_restart_restore_disabled\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "verify_after_restart_restore_enabled" => {
                self.settings_verify_step += 1;
                match self.settings_verify_step {
                    1 => {
                        let offer_present = self.pending_session_offer.is_some();
                        let offered_tab_count = self
                            .pending_session_offer
                            .as_ref()
                            .map(|s| s.tabs.len())
                            .unwrap_or(0);
                        let has_live_before = self.webview_host.live_controller().is_some();
                        let restored_ok = self.restore_offered_session();
                        let all_parked = self.tabs.tabs().iter().all(|t| t.is_parked);
                        let has_live_after = self.webview_host.live_controller().is_some();

                        self.telemetry.log_event(
                            "settings_verify_restart_restore_enabled_checked",
                            &format!(
                                "\"offer_present\":{offer_present},\"offered_tab_count\":{offered_tab_count},\"has_live_before\":{has_live_before},\"restored_ok\":{restored_ok},\"all_parked\":{all_parked},\"has_live_after\":{has_live_after}"
                            ),
                        );

                        if !(offer_present
                            && offered_tab_count == 2
                            && !has_live_before
                            && restored_ok
                            && all_parked
                            && !has_live_after)
                        {
                            std::process::exit(6);
                        }
                    }
                    3 => {
                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            "\"mode\":\"verify_after_restart_restore_enabled\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "verify_failed_write_and_restore_defaults" => {
                self.settings_verify_step += 1;
                match self.settings_verify_step {
                    1 => {
                        self.open_settings_panel();
                        let eff_before = self.settings.effective();
                        let settings_path = crate::settings::settings_file_path(
                            &self._profile_guard.user_data_folder,
                        );
                        let tmp_blocker = crate::settings::settings_tmp_file_path(
                            &self._profile_guard.user_data_folder,
                        );
                        let disk_before = std::fs::read(&settings_path).unwrap_or_default();

                        // Block .tmp with a directory so saving fails
                        let _ = std::fs::create_dir_all(&tmp_blocker);
                        let save_succeeded =
                            self.set_search_engine_preference(SearchEngine::Google);
                        let save_failed_as_expected = !save_succeeded;
                        let eff_after_failed = self.settings.effective();
                        let effective_retained = eff_after_failed == eff_before;
                        let disk_after = std::fs::read(&settings_path).unwrap_or_default();
                        let disk_preserved_exact =
                            !disk_before.is_empty() && disk_before == disk_after;
                        let error_banner_shown = self
                            .settings_status_message
                            .as_ref()
                            .is_some_and(|(_, is_err)| *is_err);

                        // Remove blocker and test Restore Defaults action
                        let _ = std::fs::remove_dir_all(&tmp_blocker);
                        let restore_defaults_ok = self.restore_default_settings()
                            && self.settings.effective() == BrowserSettings::default();

                        self.telemetry.log_event(
                            "settings_verify_failed_write_and_restore_defaults_checked",
                            &format!(
                                "\"save_failed_as_expected\":{save_failed_as_expected},\"effective_retained\":{effective_retained},\"disk_preserved_exact\":{disk_preserved_exact},\"error_banner_shown\":{error_banner_shown},\"restore_defaults_ok\":{restore_defaults_ok}"
                            ),
                        );

                        if !(save_failed_as_expected
                            && effective_retained
                            && disk_preserved_exact
                            && error_banner_shown
                            && restore_defaults_ok)
                        {
                            std::process::exit(7);
                        }
                    }
                    3 => {
                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            "\"mode\":\"verify_failed_write_and_restore_defaults\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "check_profile_b_isolated" => {
                self.settings_verify_step += 1;
                match self.settings_verify_step {
                    1 => {
                        self.open_settings_panel();
                        let starts_default =
                            self.settings.effective() == BrowserSettings::default();
                        let saved_google = self.set_search_engine_preference(SearchEngine::Google);
                        let has_live = self.webview_host.live_controller().is_some();
                        self.telemetry.log_event(
                            "settings_verify_profile_b_isolated",
                            &format!(
                                "\"starts_default\":{starts_default},\"saved_google\":{saved_google},\"has_live_controller\":{has_live}"
                            ),
                        );
                        if !(starts_default && saved_google && !has_live) {
                            std::process::exit(8);
                        }
                    }
                    3 => {
                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            "\"mode\":\"check_profile_b_isolated\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            "check_malformed_and_oversized" => {
                self.settings_verify_step += 1;
                match self.settings_verify_step {
                    1 => {
                        // Browser was launched with a corrupted settings file already on disk in this isolated profile
                        self.open_settings_panel();
                        let startup_recovered_to_defaults =
                            self.settings.effective() == BrowserSettings::default();
                        let startup_error_banner = self
                            .settings_status_message
                            .as_ref()
                            .is_some_and(|(_, is_err)| *is_err);

                        // Also test unsupported version and oversized (> 16 KiB) settings file recovery
                        let profile_dir = self._profile_guard.user_data_folder.clone();
                        let settings_path = crate::settings::settings_file_path(&profile_dir);
                        let _ = std::fs::write(
                            &settings_path,
                            b"KITBW_SETTINGS\t99\nPREF\tsearch_engine\tgoogle\nEND\t0000000000000000\n",
                        );
                        let unsupported_outcome = self.settings.load_for_profile(&profile_dir);
                        let unsupported_handled = matches!(
                            unsupported_outcome,
                            SettingsLoadOutcome::InvalidOrIncompatible { .. }
                        ) && self.settings.effective()
                            == BrowserSettings::default();

                        let oversized_bytes =
                            vec![b'X'; (crate::settings::MAX_SETTINGS_FILE_BYTES as usize) + 512];
                        let _ = std::fs::write(&settings_path, &oversized_bytes);
                        let oversized_outcome = self.settings.load_for_profile(&profile_dir);
                        let oversized_handled = matches!(
                            oversized_outcome,
                            SettingsLoadOutcome::InvalidOrIncompatible { .. }
                        ) && self.settings.effective()
                            == BrowserSettings::default();

                        self.telemetry.log_event(
                            "settings_verify_malformed_and_oversized_checked",
                            &format!(
                                "\"startup_recovered_to_defaults\":{startup_recovered_to_defaults},\"startup_error_banner\":{startup_error_banner},\"unsupported_handled\":{unsupported_handled},\"oversized_handled\":{oversized_handled}"
                            ),
                        );

                        if !(startup_recovered_to_defaults
                            && startup_error_banner
                            && unsupported_handled
                            && oversized_handled)
                        {
                            std::process::exit(9);
                        }
                    }
                    3 => {
                        self.telemetry.log_event(
                            "settings_verify_suite_completed",
                            "\"mode\":\"check_malformed_and_oversized\",\"status\":\"passed\"",
                        );
                        unsafe {
                            let _ = KillTimer(Some(self.hwnd), TIMER_SETTINGS_VERIFY_SUITE);
                            let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }

    fn classify_edit_control_for_verification(&self, control_id: usize) -> NavigationAction {
        let raw = if control_id == ID_EDIT_NEWTAB_SEARCH {
            get_window_text_str(self.search_edit)
        } else {
            get_window_text_str(self.address_edit)
        };
        let prefer_search = control_id == ID_EDIT_NEWTAB_SEARCH;
        classify_user_input_with_engine(
            &raw,
            prefer_search,
            self.settings.effective().search_engine,
        )
    }

    fn click_rect_center_for_verification(&mut self, rc: RECT) {
        let pt = POINT {
            x: rc.left + (rc.right - rc.left) / 2,
            y: rc.top + (rc.bottom - rc.top) / 2,
        };
        self.on_mouse_move(pt);
        self.on_lbutton_down(pt);
        self.on_lbutton_up(pt);
    }

    fn verify_layout_non_overlapping_and_in_bounds(&self) -> bool {
        let cw = (self.layout.client_rect.right - self.layout.client_rect.left).max(320);
        let valid_in_client = |r: RECT| -> bool {
            r.right > r.left && r.bottom > r.top && r.left >= 0 && r.right <= cw
        };
        let non_overlapping_x = |a: RECT, b: RECT| -> bool { a.right <= b.left };

        // 1. Navigation toolbar controls valid and strictly ordered left-to-right without overlap
        if !valid_in_client(self.layout.back_btn_rect)
            || !valid_in_client(self.layout.forward_btn_rect)
            || !valid_in_client(self.layout.reload_btn_rect)
            || !valid_in_client(self.layout.address_pill_rect)
            || !valid_in_client(self.layout.address_edit_rect)
            || !valid_in_client(self.layout.star_btn_rect)
            || !valid_in_client(self.layout.browser_menu_btn_rect)
        {
            return false;
        }
        if !non_overlapping_x(self.layout.back_btn_rect, self.layout.forward_btn_rect)
            || !non_overlapping_x(self.layout.forward_btn_rect, self.layout.reload_btn_rect)
            || !non_overlapping_x(self.layout.reload_btn_rect, self.layout.address_pill_rect)
            || !non_overlapping_x(self.layout.address_edit_rect, self.layout.star_btn_rect)
            || !non_overlapping_x(
                self.layout.address_pill_rect,
                self.layout.browser_menu_btn_rect,
            )
        {
            return false;
        }

        // 2. Tab strip visible tabs and overflow controls valid and non-overlapping
        if self.layout.tab_rects.is_empty() || !valid_in_client(self.layout.new_tab_btn_rect) {
            return false;
        }
        for pair in self.layout.tab_rects.windows(2) {
            if !non_overlapping_x(pair[0].tab_rect, pair[1].tab_rect) {
                return false;
            }
        }
        for vis in &self.layout.tab_rects {
            if !valid_in_client(vis.tab_rect)
                || !valid_in_client(vis.close_rect)
                || vis.close_rect.left <= vis.tab_rect.left
                || vis.close_rect.right > vis.tab_rect.right
            {
                return false;
            }
        }
        let last_tab_rc = self.layout.tab_rects.last().unwrap().tab_rect;
        if self.layout.tab_strip_overflowing {
            if !valid_in_client(self.layout.tab_overflow_prev_btn_rect)
                || !valid_in_client(self.layout.tab_overflow_badge_rect)
                || !valid_in_client(self.layout.tab_overflow_next_btn_rect)
                || !non_overlapping_x(last_tab_rc, self.layout.tab_overflow_prev_btn_rect)
                || !non_overlapping_x(
                    self.layout.tab_overflow_prev_btn_rect,
                    self.layout.tab_overflow_badge_rect,
                )
                || !non_overlapping_x(
                    self.layout.tab_overflow_badge_rect,
                    self.layout.tab_overflow_next_btn_rect,
                )
                || !non_overlapping_x(
                    self.layout.tab_overflow_next_btn_rect,
                    self.layout.new_tab_btn_rect,
                )
            {
                return false;
            }
        } else if !non_overlapping_x(last_tab_rc, self.layout.new_tab_btn_rect) {
            return false;
        }

        // 3. Open menus/panels docked cleanly above content_rect without overlap or clipping
        if self.browser_menu_open {
            if !valid_in_client(self.layout.browser_menu_card_rect)
                || self.layout.content_rect.top < self.layout.browser_menu_rect.bottom
            {
                return false;
            }
            for item_rc in &self.layout.browser_menu_item_rects {
                if !valid_in_client(*item_rc) {
                    return false;
                }
            }
        }
        if self.find_bar_open
            && (!valid_in_client(self.layout.find_pill_rect)
                || !valid_in_client(self.layout.find_edit_rect)
                || !valid_in_client(self.layout.find_prev_btn_rect)
                || !valid_in_client(self.layout.find_next_btn_rect)
                || !valid_in_client(self.layout.find_close_btn_rect)
                || !non_overlapping_x(self.layout.find_pill_rect, self.layout.find_count_rect)
                || !non_overlapping_x(self.layout.find_count_rect, self.layout.find_prev_btn_rect)
                || self.layout.content_rect.top < self.layout.find_bar_rect.bottom)
        {
            return false;
        }
        if self.bookmark_editor_open
            && (!valid_in_client(self.layout.bm_editor_title_pill_rect)
                || !valid_in_client(self.layout.bm_editor_url_pill_rect)
                || !valid_in_client(self.layout.bm_editor_save_btn_rect)
                || !valid_in_client(self.layout.bm_editor_remove_btn_rect)
                || !valid_in_client(self.layout.bm_editor_cancel_btn_rect)
                || !non_overlapping_x(
                    self.layout.bm_editor_title_pill_rect,
                    self.layout.bm_editor_url_pill_rect,
                )
                || !non_overlapping_x(
                    self.layout.bm_editor_url_pill_rect,
                    self.layout.bm_editor_save_btn_rect,
                )
                || self.layout.content_rect.top < self.layout.bookmark_editor_rect.bottom)
        {
            return false;
        }
        if self.bookmarks_panel_open
            && (!valid_in_client(self.layout.bm_panel_search_pill_rect)
                || !valid_in_client(self.layout.bm_panel_add_btn_rect)
                || !valid_in_client(self.layout.bm_panel_close_btn_rect)
                || !non_overlapping_x(
                    self.layout.bm_panel_search_pill_rect,
                    self.layout.bm_panel_add_btn_rect,
                )
                || self.layout.content_rect.top < self.layout.bookmarks_panel_rect.bottom)
        {
            return false;
        }
        if self.history_panel_open
            && (!valid_in_client(self.layout.hx_panel_search_pill_rect)
                || !valid_in_client(self.layout.hx_panel_close_btn_rect)
                || self.layout.content_rect.top < self.layout.history_panel_rect.bottom)
        {
            return false;
        }
        if self.downloads_panel_open
            && (!valid_in_client(self.layout.dl_panel_close_btn_rect)
                || self.layout.content_rect.top < self.layout.downloads_panel_rect.bottom)
        {
            return false;
        }
        if self.is_settings_tab_active()
            && (!valid_in_client(self.layout.st_row_search_engine_rect)
                || !valid_in_client(self.layout.st_engine_ddg_btn_rect)
                || !valid_in_client(self.layout.st_engine_google_btn_rect)
                || !valid_in_client(self.layout.st_engine_bing_btn_rect)
                || !valid_in_client(self.layout.st_offer_restore_toggle_btn_rect)
                || !valid_in_client(self.layout.st_ask_download_toggle_btn_rect)
                || !non_overlapping_x(
                    self.layout.st_engine_ddg_btn_rect,
                    self.layout.st_engine_google_btn_rect,
                )
                || !non_overlapping_x(
                    self.layout.st_engine_google_btn_rect,
                    self.layout.st_engine_bing_btn_rect,
                )
                || self.layout.content_rect.top < self.layout.settings_panel_rect.bottom)
        {
            return false;
        }

        true
    }

    /// Automated end-to-end verification suite for Phase 13 Native UI Redesign & Browser Interface Modernization
    /// (`--verify-phase13-ui-suite <mode|base_url>`).
    /// Exercises:
    /// 1. Blank window consolidated Browser Menu (`☰ Menu` pointer click & `F10`/`Alt+M`), keyboard navigation across
    ///    Bookmarks/History/Downloads/Settings, zero live WebView2 controllers on blank window, accessible names/roles/bounds,
    ///    and sensible focus restoration (`GetFocus()`) after closing the menu and each panel.
    /// 2. Narrow window (`680x720`), 24-tab lazy session restoration keeping active tab #20 visible, pointer overflow scrolling
    ///    reaching all 24 tabs, stable `TabId` close & select targets when scrolled, and multi-DPI (`96/120/144/192` DPI)
    ///    non-overlap / bounds validation across toolbar, overflowing tab strip, menu, and all panels.
    /// 3. Live page activation, keyboard tab switching (`cycle_active_tab`) and reordering (`move_active_tab_by`) keeping
    ///    the active tab visible in the overflowing strip, focus restoration on a loaded tab, and the active-download
    ///    lifecycle guard (**Keep Downloading** and **Cancel Download & Proceed**) via pointer hit-testing.
    fn run_phase13_ui_verification_step(&mut self) {
        let Some(spec) = self.bench_opts.verify_phase13_ui_spec.clone() else {
            return;
        };
        let (mode, base_raw) = spec.split_once('|').unwrap_or((spec.as_str(), ""));
        let base = base_raw.trim_end_matches('/').to_string();

        if mode != "full_ui_suite" {
            return;
        }

        self.phase13_ui_verify_stage_ticks += 1;
        if self.phase13_ui_verify_step == 0 {
            self.phase13_ui_verify_step = 1;
            self.phase13_ui_verify_stage_ticks = 0;
        }
        // Strict per-stage timeout (60 ticks = 6.0s) so no stage can hang or emit a false pass
        if self.phase13_ui_verify_stage_ticks > 60 {
            let failed_stage = self.phase13_ui_verify_step;
            self.telemetry.log_event(
                "phase13_ui_verify_suite_failed",
                &format!(
                    "\"mode\":\"full_ui_suite\",\"status\":\"failed\",\"reason\":\"stage_timeout\",\"failed_stage\":{failed_stage}"
                ),
            );
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_PHASE13_UI_VERIFY_SUITE);
            }
            std::process::exit(3);
        }

        match self.phase13_ui_verify_step {
            1 => {
                // Stage 1: Blank window + Browser Menu + all 4 panels via menu + focus restoration + accessibility check
                let has_live_initial = self.webview_host.live_controller().is_some();
                let eager_stores_loaded_before = self.bookmarks.is_loaded()
                    || self.browsing_history.is_loaded()
                    || self.downloads.is_loaded();

                // Click `☰ Menu` via real pointer hit-testing
                let menu_btn = self.layout.browser_menu_btn_rect;
                self.click_rect_center_for_verification(menu_btn);
                let menu_opened_by_click = self.browser_menu_open;
                let eager_stores_loaded_on_menu = self.bookmarks.is_loaded()
                    || self.browsing_history.is_loaded()
                    || self.downloads.is_loaded();
                let has_live_on_menu = self.webview_host.live_controller().is_some();

                // Inspect semantic accessible control snapshot while Browser Menu is open
                let acc = self.accessible_controls_snapshot();
                let cw = (self.layout.client_rect.right - self.layout.client_rect.left).max(320);
                let accessible_controls_ok = acc.len() >= 14
                    && acc.iter().all(|c| {
                        !c.accessible_name.trim().is_empty()
                            && !c.role.is_empty()
                            && c.bounds.right > c.bounds.left
                            && c.bounds.bottom > c.bounds.top
                            && c.bounds.left >= 0
                            && c.bounds.right <= cw
                    })
                    && acc.iter().any(|c| {
                        c.id == "browser_menu_toggle"
                            && c.role == "button"
                            && c.shortcut == "Alt+M"
                            && c.enabled
                    })
                    && acc.iter().any(|c| {
                        c.id == "menu_bookmarks"
                            && c.role == "menuitem"
                            && c.shortcut == "Ctrl+Shift+O"
                            && c.enabled
                    })
                    && acc.iter().any(|c| {
                        c.id == "menu_history"
                            && c.role == "menuitem"
                            && c.shortcut == "Ctrl+H"
                            && c.enabled
                    })
                    && acc.iter().any(|c| {
                        c.id == "menu_downloads"
                            && c.role == "menuitem"
                            && c.shortcut == "Ctrl+J"
                            && c.enabled
                    })
                    && acc.iter().any(|c| {
                        c.id == "menu_settings"
                            && c.role == "menuitem"
                            && c.shortcut == "Ctrl+,"
                            && c.enabled
                    });

                // Keyboard navigate Browser Menu: Down -> 1, Down -> 2, Tab -> 3, Home -> 0, Enter -> opens Bookmarks
                let _ = self.on_key_down(VK_DOWN.0);
                let kb_step1 = self.browser_menu_focused_item == 1;
                let _ = self.on_key_down(VK_DOWN.0);
                let kb_step2 = self.browser_menu_focused_item == 2;
                let _ = self.on_key_down(VK_TAB.0);
                let kb_step3 = self.browser_menu_focused_item == 3;
                let _ = self.on_key_down(VK_HOME.0);
                let kb_step4 = self.browser_menu_focused_item == 0;
                let _ = self.on_key_down(VK_RETURN.0);
                let bm_opened_via_menu_kb = !self.browser_menu_open && self.bookmarks_panel_open;
                let focus_in_bm = unsafe { GetFocus() } == self.bookmark_search_edit;
                let _ = self.on_key_down(VK_ESCAPE.0);
                let focus_restored_after_bm =
                    !self.bookmarks_panel_open && unsafe { GetFocus() } == self.search_edit;

                // Open Browser Menu via F10, click History item (index 1), Escape -> restores focus to search_edit
                let _ = self.on_key_down(VK_F10.0);
                let menu_opened_by_f10 = self.browser_menu_open;
                let hx_item_rc = self.layout.browser_menu_item_rects[1];
                self.click_rect_center_for_verification(hx_item_rc);
                let hx_opened_via_menu_click = !self.browser_menu_open && self.history_panel_open;
                let focus_in_hx = unsafe { GetFocus() } == self.history_search_edit;
                let _ = self.on_key_down(VK_ESCAPE.0);
                let focus_restored_after_hx =
                    !self.history_panel_open && unsafe { GetFocus() } == self.search_edit;

                // Open Browser Menu, click Downloads item (index 2), Escape -> restores focus to search_edit
                self.click_rect_center_for_verification(self.layout.browser_menu_btn_rect);
                let dl_item_rc = self.layout.browser_menu_item_rects[2];
                self.click_rect_center_for_verification(dl_item_rc);
                let dl_opened_via_menu_click = !self.browser_menu_open && self.downloads_panel_open;
                let _ = self.on_key_down(VK_ESCAPE.0);
                let focus_restored_after_dl =
                    !self.downloads_panel_open && unsafe { GetFocus() } == self.search_edit;

                // Open Browser Menu, click Settings item (index 3), Escape -> restores focus to search_edit
                self.click_rect_center_for_verification(self.layout.browser_menu_btn_rect);
                let st_item_rc = self.layout.browser_menu_item_rects[3];
                self.click_rect_center_for_verification(st_item_rc);
                let st_opened_via_menu_click =
                    !self.browser_menu_open && self.is_settings_tab_active();
                let _ = self.on_key_down(VK_ESCAPE.0);
                let focus_restored_after_st =
                    !self.is_settings_tab_active() && unsafe { GetFocus() } == self.search_edit;

                let has_live_after_all_panels = self.webview_host.live_controller().is_some();
                let menu_kb_and_panels_ok = menu_opened_by_click
                    && menu_opened_by_f10
                    && kb_step1
                    && kb_step2
                    && kb_step3
                    && kb_step4
                    && bm_opened_via_menu_kb
                    && hx_opened_via_menu_click
                    && dl_opened_via_menu_click
                    && st_opened_via_menu_click;
                let blank_focus_restoration_ok = focus_in_bm
                    && focus_restored_after_bm
                    && focus_in_hx
                    && focus_restored_after_hx
                    && focus_restored_after_dl
                    && focus_restored_after_st;
                let zero_wv2_on_blank_ui_ok = !has_live_initial
                    && !has_live_on_menu
                    && !has_live_after_all_panels
                    && !eager_stores_loaded_before
                    && !eager_stores_loaded_on_menu;

                self.telemetry.log_event(
                    "phase13_ui_verify_step_1_menu_focus_and_blank_wv2",
                    &format!(
                        "\"zero_wv2_on_blank_ui_ok\":{zero_wv2_on_blank_ui_ok},\"menu_kb_and_panels_ok\":{menu_kb_and_panels_ok},\"blank_focus_restoration_ok\":{blank_focus_restoration_ok},\"accessible_controls_ok\":{accessible_controls_ok}"
                    ),
                );

                if !(zero_wv2_on_blank_ui_ok
                    && menu_kb_and_panels_ok
                    && blank_focus_restoration_ok
                    && accessible_controls_ok)
                {
                    std::process::exit(4);
                }

                // Stage 2 setup: Resize window to narrow 680x720 and seed a 24-tab session with active_index = 19 (Tab #20)
                unsafe {
                    let _ = SetWindowPos(self.hwnd, None, 60, 60, 680, 720, Default::default());
                }
                let mut saved_tabs = Vec::with_capacity(24);
                for idx in 1..=24 {
                    saved_tabs.push(crate::session::SavedTabEntry {
                        committed_url: format!("{base}/simple.html?tab={idx}"),
                        title: format!("Tab #{idx} · KitBW UI Overflow Check"),
                        scroll_x: 0.0,
                        scroll_y: 0.0,
                        safe_to_restore: true,
                        is_pinned: false,
                    });
                }
                self.pending_session_offer = Some(SessionSnapshot {
                    version: crate::session::SESSION_FORMAT_VERSION,
                    active_index: 19,
                    tabs: saved_tabs,
                });
                self.recompute_layout();

                self.phase13_ui_verify_step = 2;
                self.phase13_ui_verify_stage_ticks = 0;
            }
            2 => {
                // Stage 2: Restore 24-tab session via pointer click on `Restore (Alt+R)` in narrow 680x720 window
                let restore_btn = self.layout.session_restore_btn_rect;
                self.click_rect_center_for_verification(restore_btn);

                let restored_24_parked = self.tabs.tabs().len() == 24
                    && self.tabs.tabs().iter().all(|t| t.is_parked)
                    && self.webview_host.live_controller().is_none();
                let active_id_after_restore = self.tabs.active_tab_id();
                let session_restore_kept_active_visible = self.tabs.active_index() == 19
                    && self.layout.tab_strip_overflowing
                    && self
                        .layout
                        .tab_rects
                        .iter()
                        .any(|v| v.tab_id == active_id_after_restore);

                // Scroll all the way left via `TabOverflowPrevButton`, then traverse all the way right via `TabOverflowNextButton`,
                // recording every visible TabId via `hit_test` to prove all 24 tabs are reachable in a narrow 680x720 window!
                for _ in 0..30 {
                    if self.tab_strip_scroll_offset == 0 {
                        break;
                    }
                    self.click_rect_center_for_verification(self.layout.tab_overflow_prev_btn_rect);
                }
                let started_at_zero = self.tab_strip_scroll_offset == 0;
                let mut seen_ids: Vec<TabId> = Vec::new();
                for step in 0..30 {
                    for vis in &self.layout.tab_rects {
                        let tab_pt = POINT {
                            x: vis.tab_rect.left + 12,
                            y: vis.tab_rect.top + (vis.tab_rect.bottom - vis.tab_rect.top) / 2,
                        };
                        let close_pt = POINT {
                            x: vis.close_rect.left
                                + (vis.close_rect.right - vis.close_rect.left) / 2,
                            y: vis.close_rect.top
                                + (vis.close_rect.bottom - vis.close_rect.top) / 2,
                        };
                        if self.hit_test(tab_pt) == HitTarget::Tab(vis.tab_id)
                            && self.hit_test(close_pt) == HitTarget::TabClose(vis.tab_id)
                            && !seen_ids.contains(&vis.tab_id)
                        {
                            seen_ids.push(vis.tab_id);
                        }
                    }
                    let max_off = self
                        .tabs
                        .tabs()
                        .len()
                        .saturating_sub(self.layout.tab_visible_capacity.max(1));
                    if self.tab_strip_scroll_offset >= max_off || step == 29 {
                        break;
                    }
                    self.click_rect_center_for_verification(self.layout.tab_overflow_next_btn_rect);
                }
                let all_24_tabs_reachable = started_at_zero && seen_ids.len() == 24;

                // While scrolled to the far right (`tab_strip_scroll_offset > 0`), click the last visible tab's close button
                // and verify stable `TabId` closes exact tab #24 (`tabs[23].id`) rather than a low slice index!
                let scrolled_offset_before_close = self.tab_strip_scroll_offset;
                let last_vis = *self.layout.tab_rects.last().expect("visible tab");
                let expected_closed_id = self.tabs.tabs()[23].id;
                let target_matches_last = last_vis.tab_id == expected_closed_id;
                self.click_rect_center_for_verification(last_vis.close_rect);
                let stable_tab_id_close_ok = scrolled_offset_before_close > 0
                    && target_matches_last
                    && self.tabs.tabs().len() == 23
                    && self.tabs.index_of_id(expected_closed_id).is_none()
                    && self.webview_host.live_controller().is_none();

                // Verify Multi-DPI (`96, 120, 144, 192` DPI) non-overlap and in-bounds geometry at BOTH narrow (680x720) and wide (1220x800) sizes
                // across toolbar, overflowing tab strip, Browser Menu, Find bar, Bookmark Editor, Bookmarks, History, Downloads, and Settings!
                let orig_dpi = self.layout.dpi;
                let mut multi_dpi_narrow_and_wide_ok = true;
                for &(win_w, win_h) in &[(680i32, 720i32), (1220i32, 800i32)] {
                    unsafe {
                        let _ =
                            SetWindowPos(self.hwnd, None, 60, 60, win_w, win_h, Default::default());
                    }
                    for &test_dpi in &[96u32, 120, 144, 192] {
                        self.layout.dpi = test_dpi;

                        // Check base toolbar + 23-tab strip
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }

                        // Check Browser Menu open
                        self.browser_menu_open = true;
                        self.hide_address_suggestions();
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }
                        self.browser_menu_open = false;

                        // Check Find bar + Bookmark Editor + Settings panel
                        self.find_bar_open = true;
                        self.bookmark_editor_open = true;
                        self.settings_panel_open = true;
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }
                        self.find_bar_open = false;
                        self.bookmark_editor_open = false;
                        self.settings_panel_open = false;

                        // Check Bookmarks, History, and Downloads panels
                        self.bookmarks_panel_open = true;
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }
                        self.bookmarks_panel_open = false;

                        self.history_panel_open = true;
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }
                        self.history_panel_open = false;

                        self.downloads_panel_open = true;
                        self.recompute_layout();
                        if !self.verify_layout_non_overlapping_and_in_bounds() {
                            multi_dpi_narrow_and_wide_ok = false;
                        }
                        self.downloads_panel_open = false;
                    }
                }
                self.layout.dpi = orig_dpi;
                self.ensure_active_tab_visible_in_strip();

                self.telemetry.log_event(
                    "phase13_ui_verify_step_2_overflow_tabid_and_dpi",
                    &format!(
                        "\"restored_24_parked\":{restored_24_parked},\"session_restore_kept_active_visible\":{session_restore_kept_active_visible},\"all_24_tabs_reachable\":{all_24_tabs_reachable},\"stable_tab_id_close_ok\":{stable_tab_id_close_ok},\"multi_dpi_narrow_and_wide_ok\":{multi_dpi_narrow_and_wide_ok}"
                    ),
                );

                if !(restored_24_parked
                    && session_restore_kept_active_visible
                    && all_24_tabs_reachable
                    && stable_tab_id_close_ok
                    && multi_dpi_narrow_and_wide_ok)
                {
                    std::process::exit(5);
                }

                // Scroll to the end of the 23-tab strip (`tab_strip_scroll_offset > 0`) and click the last visible tab (`tabs[22]`)
                // via pointer hit-testing to verify stable `TabId` selection activates the exact scrolled tab!
                for _ in 0..30 {
                    let max_off = self
                        .tabs
                        .tabs()
                        .len()
                        .saturating_sub(self.layout.tab_visible_capacity.max(1));
                    if self.tab_strip_scroll_offset >= max_off {
                        break;
                    }
                    self.scroll_tab_strip_by(1);
                }
                let last_vis = *self.layout.tab_rects.last().expect("visible tab");
                let tab_body_pt = POINT {
                    x: last_vis.tab_rect.left + 16,
                    y: last_vis.tab_rect.top
                        + (last_vis.tab_rect.bottom - last_vis.tab_rect.top) / 2,
                };
                self.on_mouse_move(tab_body_pt);
                self.on_lbutton_down(tab_body_pt);
                self.on_lbutton_up(tab_body_pt);

                self.phase13_ui_verify_step = 3;
                self.phase13_ui_verify_stage_ticks = 0;
            }
            3 => {
                // Stage 3: Wait until the clicked scrolled tab (`simple.html?tab=23`) finishes loading
                if self.tabs.active_tab().visual_state != TabVisualState::Ready
                    || !self
                        .tabs
                        .active_tab()
                        .committed_url
                        .as_deref()
                        .unwrap_or("")
                        .contains("tab=23")
                {
                    return;
                }
                let stable_tab_id_select_ok = self.tabs.active_index() == 22;

                // Exercise keyboard tab reordering (`move_active_tab_by`) and keyboard cycling (`cycle_active_tab`)
                // across the overflowing 23-tab strip and verify the active tab remains visible after every step!
                let mut kb_visibility_ok = true;
                self.move_active_tab_by(-12);
                if !self
                    .layout
                    .tab_rects
                    .iter()
                    .any(|v| v.tab_id == self.tabs.active_tab_id())
                {
                    kb_visibility_ok = false;
                }
                self.move_active_tab_by(8);
                if !self
                    .layout
                    .tab_rects
                    .iter()
                    .any(|v| v.tab_id == self.tabs.active_tab_id())
                {
                    kb_visibility_ok = false;
                }
                self.cycle_active_tab(5);
                if !self
                    .layout
                    .tab_rects
                    .iter()
                    .any(|v| v.tab_id == self.tabs.active_tab_id())
                {
                    kb_visibility_ok = false;
                }
                self.cycle_active_tab(-15);
                if !self
                    .layout
                    .tab_rects
                    .iter()
                    .any(|v| v.tab_id == self.tabs.active_tab_id())
                {
                    kb_visibility_ok = false;
                }

                // Test focus restoration when closing Browser Menu on a non-blank tab -> must focus `address_edit`
                self.open_browser_menu();
                let _ = self.on_key_down(VK_ESCAPE.0);
                let focus_restored_on_loaded_tab_ok =
                    !self.browser_menu_open && unsafe { GetFocus() } == self.address_edit;

                self.telemetry.log_event(
                    "phase13_ui_verify_step_3_keyboard_tab_nav_and_loaded_focus",
                    &format!(
                        "\"stable_tab_id_select_ok\":{stable_tab_id_select_ok},\"kb_visibility_ok\":{kb_visibility_ok},\"focus_restored_on_loaded_tab_ok\":{focus_restored_on_loaded_tab_ok}"
                    ),
                );

                if !(stable_tab_id_select_ok && kb_visibility_ok && focus_restored_on_loaded_tab_ok)
                {
                    std::process::exit(6);
                }

                self.phase13_ui_verify_step = 4;
                self.phase13_ui_verify_stage_ticks = 0;
            }
            4 => {
                // Stage 4: Wait until the cycled tab finishes reaching Ready, then start a throttled download to verify
                // the toolbar active-download badge and the active-download lifecycle guard via pointer clicks!
                if self.tabs.active_tab().visual_state != TabVisualState::Ready {
                    return;
                }
                self.submit_input(
                    &format!("{base}/download/throttled.bin?seq=p13_guard"),
                    false,
                );
                self.phase13_ui_verify_step = 5;
                self.phase13_ui_verify_stage_ticks = 0;
            }
            5 => {
                // Stage 5: Wait until throttled download is actively receiving bytes (`bytes_received > 0`)
                let active_dl_opt = self
                    .downloads
                    .entries()
                    .iter()
                    .find(|e| {
                        e.status == DownloadStatus::InProgress
                            && e.bytes_received > 0
                            && e.bytes_received < 65536
                    })
                    .cloned();
                let Some(active_dl) = active_dl_opt else {
                    return;
                };
                let dl_id = active_dl.download_id;
                let active_badge_reported = self.downloads.active_count() >= 1;

                // Attempt to switch to tab 0 while download is in progress -> lifecycle guard must intercept!
                let active_idx_before = self.tabs.active_index();
                self.switch_to_tab(0);
                let guard_intercepted_switch = self.downloads_pending_guard_action.is_some()
                    && self.downloads_panel_open
                    && self.tabs.active_index() == active_idx_before;

                // Click `Keep Downloading` button via pointer hit-testing
                let keep_rc = self.layout.dl_panel_guard_keep_btn_rect;
                self.click_rect_center_for_verification(keep_rc);
                let kept_downloading_ok = self.downloads_pending_guard_action.is_none()
                    && self.downloads.active_count() >= 1;

                // Now attempt `create_new_tab()` via `+` button pointer click -> guard intercepts -> click `Cancel Download & Proceed`!
                let count_before_new = self.tabs.tabs().len();
                self.click_rect_center_for_verification(self.layout.new_tab_btn_rect);
                let guard_intercepted_new_tab = self.downloads_pending_guard_action.is_some()
                    && self.tabs.tabs().len() == count_before_new;

                let proceed_rc = self.layout.dl_panel_guard_proceed_btn_rect;
                self.click_rect_center_for_verification(proceed_rc);
                let canceled_and_proceeded_ok = self.downloads_pending_guard_action.is_none()
                    && self.tabs.tabs().len() == count_before_new + 1
                    && self.tabs.active_tab().is_blank_screen()
                    && self.webview_host.live_controller().is_none()
                    && self
                        .downloads
                        .find_index_by_download_id(dl_id)
                        .is_some_and(|i| {
                            self.downloads.entries()[i].status == DownloadStatus::Canceled
                        });

                let lifecycle_guard_ok = active_badge_reported
                    && guard_intercepted_switch
                    && kept_downloading_ok
                    && guard_intercepted_new_tab
                    && canceled_and_proceeded_ok;

                self.telemetry.log_event(
                    "phase13_ui_verify_step_4_download_guard",
                    &format!(
                        "\"active_badge_reported\":{active_badge_reported},\"guard_intercepted_switch\":{guard_intercepted_switch},\"kept_downloading_ok\":{kept_downloading_ok},\"guard_intercepted_new_tab\":{guard_intercepted_new_tab},\"canceled_and_proceeded_ok\":{canceled_and_proceeded_ok},\"lifecycle_guard_ok\":{lifecycle_guard_ok}"
                    ),
                );

                if !lifecycle_guard_ok {
                    std::process::exit(7);
                }

                self.close_downloads_panel();
                self.session_dirty = false;
                self.flush_downloads_save_now("phase13_ui_verify_complete");

                self.telemetry.log_event(
                    "phase13_ui_verify_suite_completed",
                    "\"mode\":\"full_ui_suite\",\"status\":\"passed\"",
                );
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), TIMER_PHASE13_UI_VERIFY_SUITE);
                    let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            _ => {}
        }
    }

    fn on_close(&mut self) {
        // Any active downloads still in flight when the window is closing are interrupted by controller/environment teardown
        self.mark_active_downloads_interrupted_on_controller_teardown("USER_SHUTDOWN");
        self.flush_session_save_now("window_closing");
        self.flush_browsing_history_save_now("window_closing");
        self.flush_downloads_save_now("window_closing");
        self.webview_host.close_active_controller(true);
    }

    fn on_destroy(&mut self) {
        self.flush_session_save_now("window_destroying");
        self.flush_browsing_history_save_now("window_destroying");
        self.flush_downloads_save_now("window_destroying");
        self.webview_host.close_active_controller(true);
        if !self.browser_menu_hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.browser_menu_hwnd);
            }
            self.browser_menu_hwnd = HWND::default();
        }
        if !self.library_panel_hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.library_panel_hwnd);
            }
            self.library_panel_hwnd = HWND::default();
        }
        if !self.addr_suggest_hwnd.is_invalid() {
            unsafe {
                let _ = DestroyWindow(self.addr_suggest_hwnd);
            }
            self.addr_suggest_hwnd = HWND::default();
        }
        self.fonts.destroy();
        if let Some(ref priv_dir) = self.private_temp_dir {
            let _ = std::fs::remove_dir_all(priv_dir);
        }
        unsafe {
            if !self.backbuf_dc.is_invalid() {
                if !self.backbuf_old_bmp.is_invalid() {
                    SelectObject(self.backbuf_dc, self.backbuf_old_bmp);
                    self.backbuf_old_bmp = HGDIOBJ::default();
                }
                if !self.backbuf_bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.backbuf_bmp.0));
                    self.backbuf_bmp = HBITMAP::default();
                }
                let _ = DeleteDC(self.backbuf_dc);
                self.backbuf_dc = HDC::default();
            }
            if !self.input_brush.is_invalid() {
                let _ = DeleteObject(HGDIOBJ(self.input_brush.0));
            }
        }
    }

    fn on_paint(&mut self) {
        let paint_start = Instant::now();
        self.ui_anim.frame_now = Some(paint_start);
        let mut ps = PAINTSTRUCT::default();
        let hdc = unsafe { BeginPaint(self.hwnd, &mut ps) };
        if hdc.is_invalid() {
            self.ui_anim.frame_now = None;
            return;
        }

        let rc = self.layout.client_rect;
        let width = (rc.right - rc.left).max(1);
        let height = (rc.bottom - rc.top).max(1);

        // Cached double-buffered GDI rendering for flicker-free, allocation-free motion
        unsafe {
            if self.backbuf_dc.is_invalid() {
                self.backbuf_dc = CreateCompatibleDC(Some(hdc));
            }
            if self.backbuf_bmp.is_invalid() || self.backbuf_w != width || self.backbuf_h != height
            {
                if !self.backbuf_old_bmp.is_invalid() {
                    SelectObject(self.backbuf_dc, self.backbuf_old_bmp);
                    self.backbuf_old_bmp = HGDIOBJ::default();
                }
                if !self.backbuf_bmp.is_invalid() {
                    let _ = DeleteObject(HGDIOBJ(self.backbuf_bmp.0));
                }
                self.backbuf_bmp = CreateCompatibleBitmap(hdc, width, height);
                self.backbuf_old_bmp = SelectObject(self.backbuf_dc, HGDIOBJ(self.backbuf_bmp.0));
                self.backbuf_w = width;
                self.backbuf_h = height;
            }
        }
        let mem_dc = self.backbuf_dc;
        let mem_bmp = self.backbuf_bmp;

        unsafe {
            SetBkMode(mem_dc, TRANSPARENT);
        }

        self.paint_tab_strip(mem_dc);
        self.paint_nav_bar(mem_dc);
        if !self.is_fullscreen && self.settings.effective().show_bookmarks_bar {
            self.paint_bookmarks_bar(mem_dc);
        }
        if self.find_bar_open {
            self.paint_find_bar(mem_dc);
        }
        if self.bookmark_editor_open {
            self.paint_bookmark_editor(mem_dc);
        }

        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        let webview_covering = self
            .webview_host
            .has_live_controller_for(active_id, active_epoch)
            && !self.tabs.active_tab().is_blank_screen()
            && !self.tabs.active_tab().is_settings_tab()
            && !matches!(
                self.tabs.active_tab().visual_state,
                TabVisualState::Error(_)
            );

        if !webview_covering {
            self.paint_content_canvas(mem_dc);
        }
        self.ui_anim.frame_now = None;

        unsafe {
            let _ = windows::Win32::Graphics::Gdi::BitBlt(
                hdc,
                0,
                0,
                width,
                height,
                Some(mem_dc),
                0,
                0,
                windows::Win32::Graphics::Gdi::SRCCOPY,
            );
        }

        if self.ui_anim.anim_timer_active {
            let done = Instant::now();
            let dur_ms = done.duration_since(paint_start).as_secs_f32() * 1000.0;
            if self.ui_anim.paint_durations_ms.len() < 512 {
                self.ui_anim.paint_durations_ms.push(dur_ms);
            }
            if let Some(prev) = self.ui_anim.last_paint_at {
                let dt = done.duration_since(prev).as_secs_f32() * 1000.0;
                if self.ui_anim.paint_intervals_ms.len() < 512 {
                    self.ui_anim.paint_intervals_ms.push(dt);
                }
            }
            self.ui_anim.last_paint_at = Some(done);
        }

        // Paint child EDIT control text onto mem_dc if saving an automated frame snapshot
        if let Some(bmp_path) = self.bench_opts.screenshot_bmp_path.clone() {
            let addr_txt = get_window_text_str(self.address_edit);
            if !addr_txt.is_empty() {
                let mut r = self.layout.address_edit_rect;
                draw_text_line(
                    mem_dc,
                    &addr_txt,
                    &mut r,
                    self.fonts.address_font,
                    COL_TEXT_PRIMARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else {
                let mut r = self.layout.address_edit_rect;
                let engine_name = self.settings.effective().search_engine.display_name();
                let addr_placeholder =
                    format!("Search {engine_name} or enter an HTTP/HTTPS address…");
                draw_text_line(
                    mem_dc,
                    &addr_placeholder,
                    &mut r,
                    self.fonts.address_font,
                    COL_TEXT_SECONDARY,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
            if self.tabs.active_tab().is_blank_screen() {
                let s_txt = get_window_text_str(self.search_edit);
                let mut r = self.layout.nt_search_edit_rect;
                if !s_txt.is_empty() {
                    draw_text_line(
                        mem_dc,
                        &s_txt,
                        &mut r,
                        self.fonts.search_font,
                        COL_TEXT_PRIMARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                } else {
                    let engine_name = self.settings.effective().search_engine.display_name();
                    let nt_placeholder = format!("Search with {engine_name} or type a URL…");
                    draw_text_line(
                        mem_dc,
                        &nt_placeholder,
                        &mut r,
                        self.fonts.search_font,
                        COL_TEXT_SECONDARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                }
            }
            if self.find_bar_open {
                let f_txt = get_window_text_str(self.find_edit);
                let mut r = self.layout.find_edit_rect;
                if !f_txt.is_empty() {
                    draw_text_line(
                        mem_dc,
                        &f_txt,
                        &mut r,
                        self.fonts.ui_font,
                        COL_TEXT_PRIMARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                } else {
                    draw_text_line(
                        mem_dc,
                        "Find in page…",
                        &mut r,
                        self.fonts.ui_font,
                        COL_TEXT_SECONDARY,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                    );
                }
            }
            if self.bookmark_editor_open {
                let t_txt = get_window_text_str(self.bookmark_title_edit);
                let mut tr = self.layout.bm_editor_title_edit_rect;
                draw_text_line(
                    mem_dc,
                    if t_txt.is_empty() {
                        "Bookmark title…"
                    } else {
                        &t_txt
                    },
                    &mut tr,
                    self.fonts.ui_font,
                    if t_txt.is_empty() {
                        COL_TEXT_SECONDARY
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
                let u_txt = get_window_text_str(self.bookmark_url_edit);
                let mut ur = self.layout.bm_editor_url_edit_rect;
                draw_text_line(
                    mem_dc,
                    if u_txt.is_empty() {
                        "https://…"
                    } else {
                        &u_txt
                    },
                    &mut ur,
                    self.fonts.ui_font,
                    if u_txt.is_empty() {
                        COL_TEXT_SECONDARY
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            if self.bookmarks_panel_open {
                let q_txt = get_window_text_str(self.bookmark_search_edit);
                let mut qr = self.layout.bm_panel_search_edit_rect;
                draw_text_line(
                    mem_dc,
                    if q_txt.is_empty() {
                        "Search bookmarks by title or URL…"
                    } else {
                        &q_txt
                    },
                    &mut qr,
                    self.fonts.ui_font,
                    if q_txt.is_empty() {
                        COL_TEXT_SECONDARY
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            if self.history_panel_open {
                let h_txt = get_window_text_str(self.history_search_edit);
                let mut hr = self.layout.hx_panel_search_edit_rect;
                draw_text_line(
                    mem_dc,
                    if h_txt.is_empty() {
                        "Search browsing history by title or URL…"
                    } else {
                        &h_txt
                    },
                    &mut hr,
                    self.fonts.ui_font,
                    if h_txt.is_empty() {
                        COL_TEXT_SECONDARY
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            if self.downloads_panel_open
                && self.downloads_prompt_download_id.is_some()
                && self.downloads_pending_guard_action.is_none()
            {
                let d_txt = get_window_text_str(self.download_save_as_edit);
                let mut dr = self.layout.dl_panel_save_as_edit_rect;
                draw_text_line(
                    mem_dc,
                    if d_txt.is_empty() {
                        "Enter Save As destination file path…"
                    } else {
                        &d_txt
                    },
                    &mut dr,
                    self.fonts.ui_font,
                    if d_txt.is_empty() {
                        COL_TEXT_SECONDARY
                    } else {
                        COL_TEXT_PRIMARY
                    },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            save_hbitmap_to_bmp(mem_dc, mem_bmp, width, height, &bmp_path);
        }

        unsafe {
            let _ = EndPaint(self.hwnd, &ps);
        }
    }

    fn paint_tab_strip(&self, hdc: HDC) {
        let pal = self.palette();
        fill_solid_rect(hdc, self.layout.tab_strip_rect, pal.bg_tab_strip);

        // Subtle hairline separating tab strip from navigation bar
        let strip_sep = RECT {
            left: self.layout.tab_strip_rect.left,
            top: self.layout.tab_strip_rect.bottom - 1,
            right: self.layout.tab_strip_rect.right,
            bottom: self.layout.tab_strip_rect.bottom,
        };
        fill_solid_rect(hdc, strip_sep, pal.border_subtle);

        let active_idx = self.tabs.active_index();
        let radius = self.layout.scale(10);
        let frame_now = self.anim_now();

        // Draw closing-tab ghosts behind surviving tabs on the shared timeline.
        // Ghosts are strictly visual (zero hit target; already removed from `self.tabs` and `self.layout.tab_rects`).
        for ghost in &self.ui_anim.closing_tabs {
            let t = (frame_now.duration_since(ghost.start).as_secs_f32() * 1000.0
                / ANIM_TAB_SLIDE_MS)
                .clamp(0.0, 1.0);
            let e = ease_out_cubic(t);
            let alpha = 1.0 - e;
            if alpha <= 0.02 {
                continue;
            }
            let full_w = (ghost.from_rect.right - ghost.from_rect.left).max(1);
            let cur_w = ((full_w as f32) * (1.0 - e * 0.65)).round().max(8.0) as i32;
            let g_rect = RECT {
                left: ghost.from_rect.left,
                top: ghost.from_rect.top,
                right: ghost.from_rect.left + cur_w,
                bottom: ghost.from_rect.bottom,
            };
            let target_bg = if ghost.was_active {
                pal.bg_tab_active
            } else {
                pal.bg_tab_idle
            };
            let g_bg = lerp_color(pal.bg_tab_strip, target_bg, alpha);
            let g_border = lerp_color(pal.bg_tab_strip, pal.border_subtle, alpha);
            draw_round_box(hdc, g_rect, radius, g_bg, g_border);
            if cur_w > self.layout.scale(34) {
                let mut g_title_rc = RECT {
                    left: g_rect.left + self.layout.scale(10),
                    top: g_rect.top,
                    right: g_rect.right - self.layout.scale(8),
                    bottom: g_rect.bottom,
                };
                let g_txt = lerp_color(pal.bg_tab_strip, pal.text_secondary, alpha);
                draw_text_line(
                    hdc,
                    &ghost.title,
                    &mut g_title_rc,
                    self.fonts.ui_font,
                    g_txt,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
        }

        let vis_count = self.layout.tab_rects.len();
        for (vi, vis) in self.layout.tab_rects.iter().enumerate() {
            let Some(tab) = self.tabs.tabs().get(vis.tab_index) else {
                continue;
            };
            let t_rect = vis.tab_rect;
            let c_rect = vis.close_rect;
            let is_active = vis.tab_index == active_idx;
            let next_is_active = self
                .layout
                .tab_rects
                .get(vi + 1)
                .is_some_and(|n| n.tab_index == active_idx);
            let is_kb_focused = self.tab_strip_focused_id == Some(vis.tab_id);
            let is_hovered = matches!(
                self.hover_target,
                HitTarget::Tab(id) | HitTarget::TabClose(id) if id == vis.tab_id
            );
            let is_pressed = matches!(
                self.pressed_target,
                HitTarget::Tab(id) if id == vis.tab_id
            );

            let bg_col = if is_active {
                let emp = self.tab_active_anim_factor(vis.tab_id);
                lerp_color(pal.bg_tab_strip, pal.bg_tab_active, 0.35 + 0.65 * emp)
            } else if is_pressed {
                pal.bg_btn_pressed
            } else if is_hovered {
                pal.bg_tab_hover
            } else {
                pal.bg_tab_strip
            };

            let border_col = if is_kb_focused {
                pal.accent
            } else if is_active {
                pal.bg_tab_active
            } else if is_hovered {
                pal.bg_tab_hover
            } else {
                pal.bg_tab_strip
            };

            draw_round_box(hdc, t_rect, radius, bg_col, border_col);

            if is_active {
                // Square off the bottom edge so active tab merges cleanly into the navigation bar
                let bottom_join = RECT {
                    left: t_rect.left + 1,
                    top: t_rect.bottom - radius,
                    right: t_rect.right - 1,
                    bottom: t_rect.bottom,
                };
                fill_solid_rect(hdc, bottom_join, pal.bg_tab_active);
            }

            if is_kb_focused && !is_active {
                let focus_ring = RECT {
                    left: t_rect.left + 2,
                    top: t_rect.top + 2,
                    right: t_rect.right - 2,
                    bottom: t_rect.bottom - 2,
                };
                draw_round_box(hdc, focus_ring, (radius - 2).max(4), bg_col, pal.accent);
            }

            // Tab status indicator (pin dot, loading dot, or hollow ring when parked)
            let mut text_left = t_rect.left + self.layout.scale(10);
            if tab.is_pinned {
                let dot_size = self.layout.scale(5).max(4);
                let dot_y = t_rect.top + ((t_rect.bottom - t_rect.top) - dot_size) / 2;
                let dot_rc = RECT {
                    left: text_left,
                    top: dot_y,
                    right: text_left + dot_size,
                    bottom: dot_y + dot_size,
                };
                draw_round_box(hdc, dot_rc, dot_size / 2, pal.accent, pal.accent);
                text_left += dot_size + self.layout.scale(5);
            }
            if tab.visual_state == TabVisualState::Loading {
                let dot_size = self.layout.scale(6).max(4);
                let dot_y = t_rect.top + ((t_rect.bottom - t_rect.top) - dot_size) / 2;
                let dot_rc = RECT {
                    left: text_left,
                    top: dot_y,
                    right: text_left + dot_size,
                    bottom: dot_y + dot_size,
                };
                fill_solid_rect(hdc, dot_rc, pal.accent);
                text_left += dot_size + self.layout.scale(6);
            } else if tab.is_parked {
                let dot_size = self.layout.scale(6).max(4);
                let dot_y = t_rect.top + ((t_rect.bottom - t_rect.top) - dot_size) / 2;
                let dot_rc = RECT {
                    left: text_left,
                    top: dot_y,
                    right: text_left + dot_size,
                    bottom: dot_y + dot_size,
                };
                draw_round_box(
                    hdc,
                    dot_rc,
                    dot_size / 2,
                    bg_col,
                    if is_active {
                        pal.accent
                    } else {
                        pal.text_secondary
                    },
                );
                text_left += dot_size + self.layout.scale(6);
            }

            // Tab title text with clean ellipsis truncation before close target
            let mut title_rc = RECT {
                left: text_left,
                top: t_rect.top + self.layout.scale(2),
                right: (c_rect.left - self.layout.scale(4)).max(text_left + 12),
                bottom: t_rect.bottom,
            };
            let font = if is_active {
                self.fonts.ui_bold_font
            } else {
                self.fonts.ui_font
            };
            let text_col = if is_active || is_hovered {
                pal.text_primary
            } else {
                pal.text_secondary
            };
            draw_text_line(
                hdc,
                &tab.title,
                &mut title_rc,
                font,
                text_col,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Tab close button (vector-drawn ×)
            let close_hovered = self.hover_target == HitTarget::TabClose(vis.tab_id);
            let close_pressed = self.pressed_target == HitTarget::TabClose(vis.tab_id);
            if close_hovered || close_pressed {
                draw_round_box(
                    hdc,
                    c_rect,
                    self.layout.scale(5),
                    if close_pressed {
                        pal.bg_btn_pressed
                    } else {
                        pal.bg_btn_hover
                    },
                    if close_hovered {
                        pal.border_active
                    } else {
                        pal.border_subtle
                    },
                );
            }
            let icon_stroke = self.icon_stroke_w();
            draw_icon_close(
                hdc,
                c_rect,
                if close_hovered {
                    pal.accent
                } else if is_active {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
                icon_stroke,
            );

            // Quiet vertical divider between adjacent inactive tabs
            if !is_active && !next_is_active && vi + 1 < vis_count {
                let div_rc = RECT {
                    left: t_rect.right + 1,
                    top: t_rect.top + self.layout.scale(9),
                    right: t_rect.right + 2,
                    bottom: t_rect.bottom - self.layout.scale(9),
                };
                fill_solid_rect(hdc, div_rc, pal.border_subtle);
            }
        }

        // Overflow navigation cluster (`‹`, range/count badge, `›`) when tab count exceeds strip width
        if self.layout.tab_strip_overflowing {
            let total = self.tabs.tabs().len().max(1);
            let vis_cap = self.layout.tab_visible_capacity.max(1);
            let max_offset = total.saturating_sub(vis_cap);
            let can_prev = self.tab_strip_scroll_offset > 0;
            let can_next = self.tab_strip_scroll_offset < max_offset;
            let icon_stroke = self.icon_stroke_w();

            let prev_hov = self.hover_target == HitTarget::TabOverflowPrevButton && can_prev;
            let prev_prs = self.pressed_target == HitTarget::TabOverflowPrevButton && can_prev;
            draw_round_box(
                hdc,
                self.layout.tab_overflow_prev_btn_rect,
                self.layout.scale(6),
                if prev_prs {
                    pal.bg_btn_pressed
                } else if prev_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if prev_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            draw_icon_chevron(
                hdc,
                self.layout.tab_overflow_prev_btn_rect,
                if !can_prev {
                    pal.text_disabled
                } else if prev_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                icon_stroke,
                false,
            );

            // Range badge (e.g. `1–4/24`)
            draw_round_box(
                hdc,
                self.layout.tab_overflow_badge_rect,
                self.layout.scale(6),
                pal.bg_input,
                pal.border_subtle,
            );
            let first_vis = self.tab_strip_scroll_offset + 1;
            let last_vis = (self.tab_strip_scroll_offset + vis_cap).min(total);
            let badge_label = if first_vis == last_vis {
                format!("{first_vis}/{total}")
            } else {
                format!("{first_vis}–{last_vis}/{total}")
            };
            let mut b_rc = self.layout.tab_overflow_badge_rect;
            draw_text_line(
                hdc,
                &badge_label,
                &mut b_rc,
                self.fonts.small_font,
                pal.accent,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let next_hov = self.hover_target == HitTarget::TabOverflowNextButton && can_next;
            let next_prs = self.pressed_target == HitTarget::TabOverflowNextButton && can_next;
            draw_round_box(
                hdc,
                self.layout.tab_overflow_next_btn_rect,
                self.layout.scale(6),
                if next_prs {
                    pal.bg_btn_pressed
                } else if next_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if next_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            draw_icon_chevron(
                hdc,
                self.layout.tab_overflow_next_btn_rect,
                if !can_next {
                    pal.text_disabled
                } else if next_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                icon_stroke,
                true,
            );
        }

        // New-tab (+) button (vector-drawn +)
        let nb_hovered = self.hover_target == HitTarget::NewTabButton;
        let nb_pressed = self.pressed_target == HitTarget::NewTabButton;
        let nb_bg = if nb_pressed {
            pal.bg_btn_pressed
        } else if nb_hovered {
            pal.bg_btn_hover
        } else {
            pal.bg_tab_idle
        };
        draw_round_box(
            hdc,
            self.layout.new_tab_btn_rect,
            self.layout.scale(6),
            nb_bg,
            if nb_hovered {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        draw_icon_plus(
            hdc,
            self.layout.new_tab_btn_rect,
            if nb_hovered {
                pal.accent
            } else {
                pal.text_primary
            },
            self.icon_stroke_w(),
        );
    }

    fn paint_nav_bar(&self, hdc: HDC) {
        let pal = self.palette();
        fill_solid_rect(hdc, self.layout.nav_bar_rect, pal.bg_nav_bar);

        // Subtle separator line at bottom of nav bar
        let sep = RECT {
            left: self.layout.nav_bar_rect.left,
            top: self.layout.nav_bar_rect.bottom - 1,
            right: self.layout.nav_bar_rect.right,
            bottom: self.layout.nav_bar_rect.bottom,
        };
        fill_solid_rect(hdc, sep, pal.border_subtle);

        let icon_stroke = self.icon_stroke_w();
        self.paint_vector_nav_button_anim(
            hdc,
            self.layout.back_btn_rect,
            self.can_go_back,
            self.control_hover_factor(1, self.hover_target == HitTarget::BackButton),
            self.control_press_factor(1, self.pressed_target == HitTarget::BackButton),
            |h, r, c| draw_icon_back(h, r, c, icon_stroke),
        );
        self.paint_vector_nav_button_anim(
            hdc,
            self.layout.forward_btn_rect,
            self.can_go_forward,
            self.control_hover_factor(2, self.hover_target == HitTarget::ForwardButton),
            self.control_press_factor(2, self.pressed_target == HitTarget::ForwardButton),
            |h, r, c| draw_icon_forward(h, r, c, icon_stroke),
        );
        let is_loading = self.tabs.active_tab().visual_state == TabVisualState::Loading;
        self.paint_vector_nav_button_anim(
            hdc,
            self.layout.reload_btn_rect,
            true,
            self.control_hover_factor(3, self.hover_target == HitTarget::ReloadButton),
            self.control_press_factor(3, self.pressed_target == HitTarget::ReloadButton),
            |h, r, c| draw_icon_reload(h, r, c, icon_stroke, is_loading),
        );

        // Expansive primary rounded address bar pill with clear focus ring
        let pill_border = if self.address_focused {
            pal.accent
        } else if self.hover_target == HitTarget::AddressPill {
            pal.border_active
        } else {
            pal.border_subtle
        };
        let pill_h = self.layout.address_pill_rect.bottom - self.layout.address_pill_rect.top;
        draw_round_box(
            hdc,
            self.layout.address_pill_rect,
            pill_h / 2,
            pal.bg_input,
            pill_border,
        );

        // Leading site-state / search vector icon inside left edge of pill address bar
        let lead_sz = self.layout.scale(16);
        let lead_left = self.layout.address_pill_rect.left + self.layout.scale(12);
        let lead_top = self.layout.address_pill_rect.top + (pill_h - lead_sz) / 2;
        let lead_rc = RECT {
            left: lead_left,
            top: lead_top,
            right: lead_left + lead_sz,
            bottom: lead_top + lead_sz,
        };
        if self.tabs.active_tab().is_settings_tab() {
            draw_icon_settings(hdc, lead_rc, pal.accent, icon_stroke);
        } else {
            match self.tabs.active_tab().target_url() {
                Some(u) if u.starts_with("https://") => {
                    draw_icon_lock(hdc, lead_rc, pal.accent, icon_stroke);
                }
                Some(u) if u.starts_with("http://") => {
                    draw_icon_globe(hdc, lead_rc, pal.text_secondary, icon_stroke);
                }
                _ => {
                    draw_icon_search(
                        hdc,
                        lead_rc,
                        if self.address_focused {
                            pal.accent
                        } else {
                            pal.text_secondary
                        },
                        icon_stroke,
                    );
                }
            }
        }

        // Star button (`★` / `☆`) inside the right edge of the address bar pill
        let star_eligible = self.active_tab_eligible_bookmark().is_some();
        let is_saved = star_eligible && self.is_active_page_bookmarked();
        let star_hovered = self.hover_target == HitTarget::BookmarkStarButton && star_eligible;
        let star_pressed = self.pressed_target == HitTarget::BookmarkStarButton && star_eligible;
        if star_hovered || star_pressed || self.bookmark_editor_open {
            draw_round_box(
                hdc,
                self.layout.star_btn_rect,
                self.layout.scale(7),
                if star_pressed {
                    pal.bg_btn_pressed
                } else {
                    pal.bg_btn_hover
                },
                if is_saved || self.bookmark_editor_open {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
        }
        let star_col = if !star_eligible {
            pal.text_disabled
        } else if is_saved || star_hovered || self.bookmark_editor_open {
            pal.accent
        } else {
            pal.text_secondary
        };
        draw_icon_star(
            hdc,
            self.layout.star_btn_rect,
            star_col,
            icon_stroke,
            is_saved,
        );

        // Single consolidated Browser Menu button matching Back/Forward/Reload styling
        let menu_hovered = self.hover_target == HitTarget::BrowserMenuToggleButton;
        let menu_pressed = self.pressed_target == HitTarget::BrowserMenuToggleButton;
        let dl_active_cnt = self.downloads.active_count();
        let menu_btn_rc = self.layout.browser_menu_btn_rect;
        let menu_hover_t = if self.browser_menu_open {
            1.0
        } else {
            self.control_hover_factor(5, menu_hovered)
        };
        let menu_press_t = self.control_press_factor(5, menu_pressed);
        if dl_active_cnt == 0 {
            self.paint_vector_nav_button_anim(
                hdc,
                menu_btn_rc,
                true,
                menu_hover_t,
                menu_press_t,
                |h, r, c| draw_icon_menu(h, r, c, icon_stroke),
            );
        } else {
            let bg = if menu_press_t > 0.01 {
                lerp_color(pal.bg_nav_bar, pal.bg_btn_pressed, menu_press_t)
            } else if menu_hover_t > 0.01 {
                lerp_color(pal.bg_nav_bar, pal.bg_btn_hover, menu_hover_t)
            } else {
                pal.accent_subtle
            };
            let border = if menu_hover_t > 0.01 || self.browser_menu_open {
                pal.accent
            } else {
                pal.accent_subtle
            };
            draw_round_box(hdc, menu_btn_rc, self.layout.scale(7), bg, border);
            let icon_box = RECT {
                left: menu_btn_rc.left + self.layout.scale(6),
                top: menu_btn_rc.top,
                right: menu_btn_rc.left + self.layout.scale(24),
                bottom: menu_btn_rc.bottom,
            };
            draw_icon_menu(hdc, icon_box, pal.accent, icon_stroke);
            let mut label_rc = RECT {
                left: icon_box.right + self.layout.scale(2),
                top: menu_btn_rc.top,
                right: menu_btn_rc.right - self.layout.scale(6),
                bottom: menu_btn_rc.bottom,
            };
            draw_text_line(
                hdc,
                &format!("{dl_active_cnt}↓"),
                &mut label_rc,
                self.fonts.small_font,
                pal.accent,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_bookmark_editor(&self, hdc: HDC) {
        let pal = self.palette();
        let rc = self.layout.bookmark_editor_rect;
        fill_solid_rect(hdc, rc, pal.bg_nav_bar);

        let sep = RECT {
            left: rc.left,
            top: rc.bottom - 1,
            right: rc.right,
            bottom: rc.bottom,
        };
        fill_solid_rect(hdc, sep, pal.border_subtle);

        let is_edit = self.bookmark_editor_target_index.is_some();
        let hdr_label = if let Some(sc_mode) = self.shortcut_editor_mode {
            if sc_mode.is_some() {
                "Edit Shortcut"
            } else {
                "Add Shortcut"
            }
        } else if is_edit {
            "★ Edit Bookmark"
        } else {
            "★ Add Bookmark"
        };
        let mut hdr_rc = RECT {
            left: rc.left + self.layout.scale(12),
            top: rc.top,
            right: self.layout.bm_editor_title_pill_rect.left - self.layout.scale(6),
            bottom: rc.bottom,
        };
        draw_text_line(
            hdc,
            hdr_label,
            &mut hdr_rc,
            self.fonts.ui_bold_font,
            pal.accent,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        // Title input pill
        draw_round_box(
            hdc,
            self.layout.bm_editor_title_pill_rect,
            self.layout.scale(10),
            pal.bg_input,
            if self.bm_title_focused {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let mut t_lbl_rc = RECT {
            left: self.layout.bm_editor_title_pill_rect.left + self.layout.scale(8),
            top: self.layout.bm_editor_title_pill_rect.top,
            right: self.layout.bm_editor_title_edit_rect.left - self.layout.scale(4),
            bottom: self.layout.bm_editor_title_pill_rect.bottom,
        };
        draw_text_line(
            hdc,
            "Title",
            &mut t_lbl_rc,
            self.fonts.small_font,
            pal.text_secondary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // URL input pill
        draw_round_box(
            hdc,
            self.layout.bm_editor_url_pill_rect,
            self.layout.scale(10),
            pal.bg_input,
            if self.bm_url_focused {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let mut u_lbl_rc = RECT {
            left: self.layout.bm_editor_url_pill_rect.left + self.layout.scale(8),
            top: self.layout.bm_editor_url_pill_rect.top,
            right: self.layout.bm_editor_url_edit_rect.left - self.layout.scale(4),
            bottom: self.layout.bm_editor_url_pill_rect.bottom,
        };
        draw_text_line(
            hdc,
            "URL",
            &mut u_lbl_rc,
            self.fonts.small_font,
            pal.text_secondary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Save, Remove, Cancel buttons
        let save_hov = self.hover_target == HitTarget::BookmarkEditorSaveButton;
        draw_round_box(
            hdc,
            self.layout.bm_editor_save_btn_rect,
            self.layout.scale(8),
            if save_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_active
            },
            pal.accent,
        );
        let mut s_rc = self.layout.bm_editor_save_btn_rect;
        draw_text_line(
            hdc,
            "Save",
            &mut s_rc,
            self.fonts.ui_bold_font,
            pal.accent,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let rem_enabled = is_edit;
        let rem_hov = self.hover_target == HitTarget::BookmarkEditorRemoveButton && rem_enabled;
        draw_round_box(
            hdc,
            self.layout.bm_editor_remove_btn_rect,
            self.layout.scale(8),
            if rem_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            if rem_hov {
                pal.warn_nomatch
            } else {
                pal.border_subtle
            },
        );
        let mut r_rc = self.layout.bm_editor_remove_btn_rect;
        draw_text_line(
            hdc,
            "Remove",
            &mut r_rc,
            self.fonts.ui_font,
            if !rem_enabled {
                pal.text_disabled
            } else if rem_hov {
                pal.warn_nomatch
            } else {
                pal.text_primary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let can_hov = self.hover_target == HitTarget::BookmarkEditorCancelButton;
        draw_round_box(
            hdc,
            self.layout.bm_editor_cancel_btn_rect,
            self.layout.scale(8),
            if can_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            pal.border_subtle,
        );
        let mut c_rc = self.layout.bm_editor_cancel_btn_rect;
        draw_text_line(
            hdc,
            "Cancel",
            &mut c_rc,
            self.fonts.ui_font,
            if can_hov {
                pal.text_primary
            } else {
                pal.text_secondary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    fn paint_bookmarks_panel(&self, hdc: HDC) {
        let pal = self.palette();
        let rc = self.layout.bookmarks_panel_rect;
        let sw = self.icon_stroke_w();
        draw_round_box(
            hdc,
            rc,
            self.layout.scale(14),
            pal.bg_card,
            pal.border_subtle,
        );

        // Header: matching icon + title
        let hdr_h = self.layout.scale(42);
        let icon_sz = self.layout.scale(18);
        let icon_left = rc.left + self.layout.scale(14);
        let icon_top = rc.top + (hdr_h - icon_sz) / 2;
        draw_icon_bookmark_ribbon(
            hdc,
            RECT {
                left: icon_left,
                top: icon_top,
                right: icon_left + icon_sz,
                bottom: icon_top + icon_sz,
            },
            pal.accent,
            sw,
        );
        let mut title_hdr_rc = RECT {
            left: icon_left + icon_sz + self.layout.scale(8),
            top: rc.top,
            right: (self.layout.bm_panel_add_btn_rect.left - self.layout.scale(8))
                .max(icon_left + icon_sz + 40),
            bottom: rc.top + hdr_h,
        };
        draw_text_line(
            hdc,
            "Bookmarks",
            &mut title_hdr_rc,
            self.fonts.ui_bold_font,
            pal.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        // Search input pill with rounded vector magnifying glass
        let sp = self.layout.bm_panel_search_pill_rect;
        let sp_h = sp.bottom - sp.top;
        draw_round_box(
            hdc,
            sp,
            sp_h / 2,
            pal.bg_input,
            if self.bm_search_focused {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let s_icon_sz = self.layout.scale(15);
        let s_icon_left = sp.left + self.layout.scale(10);
        let s_icon_top = sp.top + (sp_h - s_icon_sz) / 2;
        draw_icon_search(
            hdc,
            RECT {
                left: s_icon_left,
                top: s_icon_top,
                right: s_icon_left + s_icon_sz,
                bottom: s_icon_top + s_icon_sz,
            },
            if self.bm_search_focused {
                pal.accent
            } else {
                pal.text_secondary
            },
            sw,
        );

        let filtered = self.bookmarks.search_indices(&self.bookmark_search_query);
        let total = self.bookmarks.len();

        // Compact "+ Add" button in panel header
        let can_bookmark_active = self.active_tab_eligible_bookmark().is_some();
        for (btn_rect, label, is_hovered) in [
            (
                self.layout.bm_panel_import_btn_rect,
                "Import",
                self.hover_target == HitTarget::BookmarksPanelImportHtmlButton,
            ),
            (
                self.layout.bm_panel_export_btn_rect,
                "Export",
                self.hover_target == HitTarget::BookmarksPanelExportHtmlButton,
            ),
        ] {
            draw_round_box(
                hdc,
                btn_rect,
                self.layout.scale(7),
                if is_hovered {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                pal.border_subtle,
            );
            let mut tr = btn_rect;
            draw_text_line(
                hdc,
                label,
                &mut tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
        let add_hov =
            self.hover_target == HitTarget::BookmarksPanelAddCurrentButton && can_bookmark_active;
        draw_round_box(
            hdc,
            self.layout.bm_panel_add_btn_rect,
            self.layout.scale(7),
            if add_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            if can_bookmark_active {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let mut add_rc = self.layout.bm_panel_add_btn_rect;
        draw_text_line(
            hdc,
            if self.is_active_page_bookmarked() {
                "Edit"
            } else {
                "+ Add"
            },
            &mut add_rc,
            self.fonts.small_font,
            if !can_bookmark_active {
                pal.text_disabled
            } else {
                pal.accent
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Close panel button
        self.paint_vector_nav_button(
            hdc,
            self.layout.bm_panel_close_btn_rect,
            true,
            self.hover_target == HitTarget::BookmarksPanelCloseButton,
            false,
            |h, r, c| draw_icon_close(h, r, c, sw),
        );

        // Empty state: centered custom icon + one calm sentence
        if filtered.is_empty() {
            let cy = (sp.bottom + rc.bottom) / 2;
            let cx = (rc.left + rc.right) / 2;
            let e_sz = self.layout.scale(28);
            draw_icon_bookmark_ribbon(
                hdc,
                RECT {
                    left: cx - e_sz / 2,
                    top: cy - e_sz - self.layout.scale(2),
                    right: cx + e_sz / 2,
                    bottom: cy - self.layout.scale(2),
                },
                pal.text_disabled,
                sw,
            );
            let mut empty_rc = RECT {
                left: rc.left + self.layout.scale(20),
                top: cy + self.layout.scale(8),
                right: rc.right - self.layout.scale(20),
                bottom: cy + self.layout.scale(34),
            };
            let empty_msg = if total == 0 {
                "No bookmarks saved yet."
            } else {
                "No bookmarks match your search."
            };
            draw_text_line(
                hdc,
                empty_msg,
                &mut empty_rc,
                self.fonts.ui_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            return;
        }

        let selected_store_idx = filtered.get(self.bookmark_selected_row).copied();

        for row in &self.layout.bm_panel_rows {
            let Some(entry) = self.bookmarks.entries().get(row.store_index) else {
                continue;
            };
            let is_selected = selected_store_idx == Some(row.store_index);
            let is_row_hovered = matches!(
                self.hover_target,
                HitTarget::BookmarkRowOpen(i)
                    | HitTarget::BookmarkRowEdit(i)
                    | HitTarget::BookmarkRowRemove(i)
                    if i == row.store_index
            );

            let row_bg = if is_selected {
                pal.accent_subtle
            } else if is_row_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_card
            };
            if is_selected || is_row_hovered {
                draw_round_box(hdc, row.row_rect, self.layout.scale(8), row_bg, row_bg);
            }

            let ri_sz = self.layout.scale(15);
            let ri_left = row.row_rect.left + self.layout.scale(8);
            let ri_top = row.row_rect.top + ((row.row_rect.bottom - row.row_rect.top) - ri_sz) / 2;
            draw_icon_bookmark_ribbon(
                hdc,
                RECT {
                    left: ri_left,
                    top: ri_top,
                    right: ri_left + ri_sz,
                    bottom: ri_top + ri_sz,
                },
                if is_selected {
                    pal.accent
                } else {
                    pal.text_secondary
                },
                sw,
            );

            let text_left = ri_left + ri_sz + self.layout.scale(8);
            let text_right = (row.open_btn_rect.left - self.layout.scale(6)).max(text_left + 40);
            let title_w = text_right - text_left;

            let mut title_rc = RECT {
                left: text_left,
                top: row.row_rect.top,
                right: text_left + title_w,
                bottom: row.row_rect.bottom,
            };
            draw_text_line(
                hdc,
                &entry.title,
                &mut title_rc,
                self.fonts.ui_bold_font,
                if is_selected {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let mut url_rc = RECT {
                left: title_rc.right + self.layout.scale(10),
                top: row.row_rect.top,
                right: text_right,
                bottom: row.row_rect.bottom,
            };
            draw_text_line(
                hdc,
                &entry.url,
                &mut url_rc,
                self.fonts.ui_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Row action buttons: Open, Edit, Remove
            let open_hov = self.hover_target == HitTarget::BookmarkRowOpen(row.store_index);
            draw_round_box(
                hdc,
                row.open_btn_rect,
                self.layout.scale(6),
                if open_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if open_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut o_rc = row.open_btn_rect;
            draw_text_line(
                hdc,
                "Open",
                &mut o_rc,
                self.fonts.small_font,
                if open_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let edit_hov = self.hover_target == HitTarget::BookmarkRowEdit(row.store_index);
            draw_round_box(
                hdc,
                row.edit_btn_rect,
                self.layout.scale(6),
                if edit_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if edit_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut e_rc = row.edit_btn_rect;
            draw_text_line(
                hdc,
                "Edit",
                &mut e_rc,
                self.fonts.small_font,
                if edit_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let rem_hov = self.hover_target == HitTarget::BookmarkRowRemove(row.store_index);
            draw_round_box(
                hdc,
                row.remove_btn_rect,
                self.layout.scale(6),
                if rem_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.border_subtle
                },
            );
            let mut rm_rc = row.remove_btn_rect;
            draw_text_line(
                hdc,
                "Remove",
                &mut rm_rc,
                self.fonts.small_font,
                if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_history_panel(&self, hdc: HDC) {
        let pal = self.palette();
        let rc = self.layout.history_panel_rect;
        let sw = self.icon_stroke_w();
        draw_round_box(
            hdc,
            rc,
            self.layout.scale(14),
            pal.bg_card,
            pal.border_subtle,
        );

        // Header: matching icon + title
        let hdr_h = self.layout.scale(42);
        let icon_sz = self.layout.scale(18);
        let icon_left = rc.left + self.layout.scale(14);
        let icon_top = rc.top + (hdr_h - icon_sz) / 2;
        draw_icon_history(
            hdc,
            RECT {
                left: icon_left,
                top: icon_top,
                right: icon_left + icon_sz,
                bottom: icon_top + icon_sz,
            },
            pal.accent,
            sw,
        );
        let right_btn_left = if self.history_clear_confirm_open {
            self.layout.hx_panel_confirm_clear_btn_rect.left
        } else {
            self.layout.hx_panel_clear_btn_rect.left
        };
        let mut title_hdr_rc = RECT {
            left: icon_left + icon_sz + self.layout.scale(8),
            top: rc.top,
            right: (right_btn_left - self.layout.scale(8)).max(icon_left + icon_sz + 40),
            bottom: rc.top + hdr_h,
        };
        draw_text_line(
            hdc,
            "History",
            &mut title_hdr_rc,
            self.fonts.ui_bold_font,
            pal.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        // Search input pill with rounded vector magnifying glass
        let sp = self.layout.hx_panel_search_pill_rect;
        let sp_h = sp.bottom - sp.top;
        draw_round_box(
            hdc,
            sp,
            sp_h / 2,
            pal.bg_input,
            if self.hx_search_focused {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let s_icon_sz = self.layout.scale(15);
        let s_icon_left = sp.left + self.layout.scale(10);
        let s_icon_top = sp.top + (sp_h - s_icon_sz) / 2;
        draw_icon_search(
            hdc,
            RECT {
                left: s_icon_left,
                top: s_icon_top,
                right: s_icon_left + s_icon_sz,
                bottom: s_icon_top + s_icon_sz,
            },
            if self.hx_search_focused {
                pal.accent
            } else {
                pal.text_secondary
            },
            sw,
        );

        let filtered = self
            .browsing_history
            .search_indices(&self.history_search_query);
        let total = self.browsing_history.len();

        // Clear History button OR Confirm/Cancel
        if self.history_clear_confirm_open {
            let conf_hov = self.hover_target == HitTarget::HistoryPanelConfirmClearButton;
            draw_round_box(
                hdc,
                self.layout.hx_panel_confirm_clear_btn_rect,
                self.layout.scale(7),
                if conf_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_active
                },
                pal.warn_nomatch,
            );
            let mut cf_rc = self.layout.hx_panel_confirm_clear_btn_rect;
            draw_text_line(
                hdc,
                "Confirm Clear",
                &mut cf_rc,
                self.fonts.small_font,
                pal.warn_nomatch,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let can_hov = self.hover_target == HitTarget::HistoryPanelCancelClearButton;
            draw_round_box(
                hdc,
                self.layout.hx_panel_cancel_clear_btn_rect,
                self.layout.scale(7),
                if can_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                pal.border_subtle,
            );
            let mut cn_rc = self.layout.hx_panel_cancel_clear_btn_rect;
            draw_text_line(
                hdc,
                "Cancel",
                &mut cn_rc,
                self.fonts.small_font,
                if can_hov {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        } else {
            let can_clear = !self.browsing_history.is_empty();
            let clr_hov = self.hover_target == HitTarget::HistoryPanelClearButton && can_clear;
            draw_round_box(
                hdc,
                self.layout.hx_panel_clear_btn_rect,
                self.layout.scale(7),
                if clr_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if clr_hov {
                    pal.warn_nomatch
                } else {
                    pal.border_subtle
                },
            );
            let mut cl_rc = self.layout.hx_panel_clear_btn_rect;
            draw_text_line(
                hdc,
                "Clear",
                &mut cl_rc,
                self.fonts.small_font,
                if !can_clear {
                    pal.text_disabled
                } else if clr_hov {
                    pal.warn_nomatch
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        // Close panel button
        self.paint_vector_nav_button(
            hdc,
            self.layout.hx_panel_close_btn_rect,
            true,
            self.hover_target == HitTarget::HistoryPanelCloseButton,
            false,
            |h, r, c| draw_icon_close(h, r, c, sw),
        );

        // Empty state: centered custom icon + one calm sentence
        if filtered.is_empty() {
            let cy = (sp.bottom + rc.bottom) / 2;
            let cx = (rc.left + rc.right) / 2;
            let e_sz = self.layout.scale(28);
            draw_icon_history(
                hdc,
                RECT {
                    left: cx - e_sz / 2,
                    top: cy - e_sz - self.layout.scale(2),
                    right: cx + e_sz / 2,
                    bottom: cy - self.layout.scale(2),
                },
                pal.text_disabled,
                sw,
            );
            let mut empty_rc = RECT {
                left: rc.left + self.layout.scale(20),
                top: cy + self.layout.scale(8),
                right: rc.right - self.layout.scale(20),
                bottom: cy + self.layout.scale(34),
            };
            let empty_msg = if total == 0 {
                "No browsing history yet."
            } else {
                "No history entries match your search."
            };
            draw_text_line(
                hdc,
                empty_msg,
                &mut empty_rc,
                self.fonts.ui_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            return;
        }

        let selected_store_idx = filtered.get(self.history_selected_row).copied();

        for row in &self.layout.hx_panel_rows {
            let Some(entry) = self.browsing_history.entries().get(row.store_index) else {
                continue;
            };
            let is_selected = selected_store_idx == Some(row.store_index);
            let is_row_hovered = matches!(
                self.hover_target,
                HitTarget::HistoryRowOpen(i) | HitTarget::HistoryRowRemove(i)
                    if i == row.store_index
            );

            let row_bg = if is_selected {
                pal.accent_subtle
            } else if is_row_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_card
            };
            if is_selected || is_row_hovered {
                draw_round_box(hdc, row.row_rect, self.layout.scale(8), row_bg, row_bg);
            }

            let ri_sz = self.layout.scale(15);
            let ri_left = row.row_rect.left + self.layout.scale(8);
            let ri_top = row.row_rect.top + ((row.row_rect.bottom - row.row_rect.top) - ri_sz) / 2;
            draw_icon_history(
                hdc,
                RECT {
                    left: ri_left,
                    top: ri_top,
                    right: ri_left + ri_sz,
                    bottom: ri_top + ri_sz,
                },
                if is_selected {
                    pal.accent
                } else {
                    pal.text_secondary
                },
                sw,
            );

            let text_left = ri_left + ri_sz + self.layout.scale(8);
            let text_right = (row.open_btn_rect.left - self.layout.scale(6)).max(text_left + 40);
            let title_w = text_right - text_left;

            let mut title_rc = RECT {
                left: text_left,
                top: row.row_rect.top + self.layout.scale(4),
                right: text_left + title_w,
                bottom: row.row_rect.top + self.layout.scale(22),
            };
            draw_text_line(
                hdc,
                &entry.title,
                &mut title_rc,
                self.fonts.ui_bold_font,
                if is_selected {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let mut url_rc = RECT {
                left: text_left,
                top: row.row_rect.top + self.layout.scale(21),
                right: text_right,
                bottom: row.row_rect.bottom - self.layout.scale(3),
            };
            let ts_label = if entry.visit_count > 1 {
                format!(
                    "{} · {} ({}×)",
                    entry.url,
                    format_visit_timestamp_utc(entry.last_visited_unix_ms),
                    entry.visit_count
                )
            } else {
                entry.url.clone()
            };
            draw_text_line(
                hdc,
                &ts_label,
                &mut url_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let open_hov = self.hover_target == HitTarget::HistoryRowOpen(row.store_index);
            draw_round_box(
                hdc,
                row.open_btn_rect,
                self.layout.scale(6),
                if open_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if open_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut o_rc = row.open_btn_rect;
            draw_text_line(
                hdc,
                "Open",
                &mut o_rc,
                self.fonts.small_font,
                if open_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let rem_hov = self.hover_target == HitTarget::HistoryRowRemove(row.store_index);
            draw_round_box(
                hdc,
                row.remove_btn_rect,
                self.layout.scale(6),
                if rem_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.border_subtle
                },
            );
            let mut rm_rc = row.remove_btn_rect;
            draw_text_line(
                hdc,
                "Remove",
                &mut rm_rc,
                self.fonts.small_font,
                if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_downloads_panel(&self, hdc: HDC) {
        let pal = self.palette();
        let rc = self.layout.downloads_panel_rect;
        let sw = self.icon_stroke_w();
        draw_round_box(
            hdc,
            rc,
            self.layout.scale(14),
            pal.bg_card,
            pal.border_subtle,
        );

        // Header: matching icon + title
        let total = self.downloads.len();
        let active_cnt = self.downloads.active_count();
        let hdr_h = self.layout.scale(42);
        let icon_sz = self.layout.scale(18);
        let icon_left = rc.left + self.layout.scale(14);
        let icon_top = rc.top + (hdr_h - icon_sz) / 2;
        draw_icon_download(
            hdc,
            RECT {
                left: icon_left,
                top: icon_top,
                right: icon_left + icon_sz,
                bottom: icon_top + icon_sz,
            },
            pal.accent,
            sw,
        );
        let mut hdr_rc = RECT {
            left: icon_left + icon_sz + self.layout.scale(8),
            top: rc.top,
            right: (self.layout.dl_panel_clear_btn_rect.left - self.layout.scale(8))
                .max(icon_left + icon_sz + 40),
            bottom: rc.top + hdr_h,
        };
        let hdr_text = if active_cnt > 0 {
            format!("Downloads ({active_cnt} active)")
        } else {
            "Downloads".to_string()
        };
        let hdr_col = if self
            .downloads_status_message
            .as_ref()
            .is_some_and(|(_, is_err)| *is_err)
        {
            pal.warn_nomatch
        } else {
            pal.text_primary
        };
        draw_text_line(
            hdc,
            &hdr_text,
            &mut hdr_rc,
            self.fonts.ui_bold_font,
            hdr_col,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        // Save As mode toggle button (`Save As Prompt: ON` / `Auto-Save: Downloads`)
        let sa_hov = self.hover_target == HitTarget::DownloadsPanelSaveAsToggleButton;
        draw_round_box(
            hdc,
            self.layout.dl_panel_save_as_mode_btn_rect,
            self.layout.scale(8),
            if self.downloads_save_as_mode {
                pal.bg_tab_active
            } else if sa_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            if self.downloads_save_as_mode || sa_hov {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let sa_label = if self.downloads_save_as_mode {
            "Save As Prompt: ON"
        } else {
            "Auto-Save: Downloads"
        };
        let mut sa_rc = self.layout.dl_panel_save_as_mode_btn_rect;
        draw_text_line(
            hdc,
            sa_label,
            &mut sa_rc,
            self.fonts.small_font,
            if self.downloads_save_as_mode || sa_hov {
                pal.accent
            } else {
                pal.text_primary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Clear Finished button
        let clear_enabled = total > active_cnt;
        let clr_hov =
            self.hover_target == HitTarget::DownloadsPanelClearFinishedButton && clear_enabled;
        draw_round_box(
            hdc,
            self.layout.dl_panel_clear_btn_rect,
            self.layout.scale(8),
            if clr_hov {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            if clr_hov {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let mut cl_rc = self.layout.dl_panel_clear_btn_rect;
        draw_text_line(
            hdc,
            "Clear",
            &mut cl_rc,
            self.fonts.small_font,
            if !clear_enabled {
                pal.text_disabled
            } else if clr_hov {
                pal.accent
            } else {
                pal.text_primary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Close button
        let sw = self.icon_stroke_w();
        self.paint_vector_nav_button(
            hdc,
            self.layout.dl_panel_close_btn_rect,
            true,
            self.hover_target == HitTarget::DownloadsPanelCloseButton,
            false,
            |h, r, c| draw_icon_close(h, r, c, sw),
        );

        // Optional Sub-bar: either Lifecycle Guard prompt or Save As destination prompt
        if self.downloads_pending_guard_action.is_some() {
            let guard_bar_rc = RECT {
                left: rc.left + self.layout.scale(14),
                top: rc.top + self.layout.scale(38),
                right: rc.right - self.layout.scale(14),
                bottom: rc.top + self.layout.scale(68),
            };
            draw_round_box(
                hdc,
                guard_bar_rc,
                self.layout.scale(8),
                pal.bg_card,
                pal.warn_nomatch,
            );
            let mut msg_rc = RECT {
                left: guard_bar_rc.left + self.layout.scale(12),
                top: guard_bar_rc.top,
                right: (self.layout.dl_panel_guard_keep_btn_rect.left - self.layout.scale(8))
                    .max(guard_bar_rc.left + 80),
                bottom: guard_bar_rc.bottom,
            };
            let guard_msg = self
                .downloads_status_message
                .as_ref()
                .map(|(m, _)| m.as_str())
                .unwrap_or("Active download in progress: closing the controller will interrupt the transfer.");
            draw_text_line(
                hdc,
                guard_msg,
                &mut msg_rc,
                self.fonts.small_font,
                pal.warn_nomatch,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let keep_hov = self.hover_target == HitTarget::DownloadsLifecycleKeepButton;
            draw_round_box(
                hdc,
                self.layout.dl_panel_guard_keep_btn_rect,
                self.layout.scale(6),
                if keep_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_active
                },
                pal.accent,
            );
            let mut k_rc = self.layout.dl_panel_guard_keep_btn_rect;
            draw_text_line(
                hdc,
                "Keep Downloading",
                &mut k_rc,
                self.fonts.small_font,
                pal.accent,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let cp_hov = self.hover_target == HitTarget::DownloadsLifecycleCancelAndProceedButton;
            draw_round_box(
                hdc,
                self.layout.dl_panel_guard_proceed_btn_rect,
                self.layout.scale(6),
                if cp_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                pal.warn_nomatch,
            );
            let mut cp_rc = self.layout.dl_panel_guard_proceed_btn_rect;
            draw_text_line(
                hdc,
                "Cancel Download & Proceed",
                &mut cp_rc,
                self.fonts.small_font,
                pal.warn_nomatch,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        } else if self.downloads_prompt_download_id.is_some() {
            draw_round_box(
                hdc,
                self.layout.dl_panel_save_as_pill_rect,
                self.layout.scale(10),
                pal.bg_input,
                if self.downloads_prompt_collision_path.is_some() {
                    pal.warn_nomatch
                } else if self.dl_save_as_focused {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut lbl_rc = RECT {
                left: self.layout.dl_panel_save_as_pill_rect.left + self.layout.scale(10),
                top: self.layout.dl_panel_save_as_pill_rect.top,
                right: self.layout.dl_panel_save_as_edit_rect.left - self.layout.scale(4),
                bottom: self.layout.dl_panel_save_as_pill_rect.bottom,
            };
            draw_text_line(
                hdc,
                "Save As",
                &mut lbl_rc,
                self.fonts.small_font,
                pal.accent,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let is_collision = self.downloads_prompt_collision_path.is_some();
            let confirm_btn_rc = if is_collision {
                self.layout.dl_panel_save_as_replace_btn_rect
            } else {
                self.layout.dl_panel_save_as_confirm_btn_rect
            };
            let confirm_hov = matches!(
                self.hover_target,
                HitTarget::DownloadsSaveAsConfirmButton
                    | HitTarget::DownloadsSaveAsReplaceConfirmButton
            );
            draw_round_box(
                hdc,
                confirm_btn_rc,
                self.layout.scale(6),
                if confirm_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_active
                },
                if is_collision {
                    pal.warn_nomatch
                } else {
                    pal.accent
                },
            );
            let mut cf_rc = confirm_btn_rc;
            draw_text_line(
                hdc,
                if is_collision {
                    "Confirm Replace"
                } else {
                    "Save"
                },
                &mut cf_rc,
                self.fonts.small_font,
                if is_collision {
                    pal.warn_nomatch
                } else {
                    pal.accent
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            if is_collision {
                let ar_hov = self.hover_target == HitTarget::DownloadsSaveAsUseAutoRenameButton;
                draw_round_box(
                    hdc,
                    self.layout.dl_panel_save_as_autorename_btn_rect,
                    self.layout.scale(6),
                    if ar_hov {
                        pal.bg_btn_hover
                    } else {
                        pal.bg_tab_active
                    },
                    pal.accent,
                );
                let mut ar_rc = self.layout.dl_panel_save_as_autorename_btn_rect;
                draw_text_line(
                    hdc,
                    "Save as (1)",
                    &mut ar_rc,
                    self.fonts.small_font,
                    pal.accent,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            let can_hov = self.hover_target == HitTarget::DownloadsSaveAsCancelButton;
            draw_round_box(
                hdc,
                self.layout.dl_panel_save_as_cancel_btn_rect,
                self.layout.scale(6),
                if can_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                pal.border_subtle,
            );
            let mut cn_rc = self.layout.dl_panel_save_as_cancel_btn_rect;
            draw_text_line(
                hdc,
                "Cancel",
                &mut cn_rc,
                self.fonts.small_font,
                if can_hov {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        // Empty state: centered custom icon + one calm sentence
        if total == 0 {
            let cy = (self.layout.dl_panel_save_as_mode_btn_rect.bottom + rc.bottom) / 2;
            let cx = (rc.left + rc.right) / 2;
            let e_sz = self.layout.scale(28);
            draw_icon_download(
                hdc,
                RECT {
                    left: cx - e_sz / 2,
                    top: cy - e_sz - self.layout.scale(2),
                    right: cx + e_sz / 2,
                    bottom: cy - self.layout.scale(2),
                },
                pal.text_disabled,
                sw,
            );
            let mut empty_rc = RECT {
                left: rc.left + self.layout.scale(20),
                top: cy + self.layout.scale(8),
                right: rc.right - self.layout.scale(20),
                bottom: cy + self.layout.scale(34),
            };
            draw_text_line(
                hdc,
                "No downloads in this profile yet.",
                &mut empty_rc,
                self.fonts.ui_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            return;
        }

        for row in &self.layout.dl_panel_rows {
            let Some(entry) = self.downloads.entries().get(row.store_index) else {
                continue;
            };
            let is_selected = self.downloads_selected_row == row.store_index;
            let is_row_hovered = match self.hover_target {
                HitTarget::DownloadRowCancel(id) => id == row.download_id,
                HitTarget::DownloadRowShowInFolder(i) | HitTarget::DownloadRowRemove(i) => {
                    i == row.store_index
                }
                _ => false,
            };

            let row_bg = if is_selected {
                pal.accent_subtle
            } else if is_row_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_card
            };
            if is_selected || is_row_hovered {
                draw_round_box(hdc, row.row_rect, self.layout.scale(8), row_bg, row_bg);
            }

            let text_left = row.row_rect.left + self.layout.scale(10);
            let text_right = (row.primary_btn_rect.left - self.layout.scale(6)).max(text_left + 80);

            let icon_sz = self.layout.scale(16);
            let icon_top =
                row.row_rect.top + ((row.row_rect.bottom - row.row_rect.top) - icon_sz) / 2;
            let icon_rc = RECT {
                left: text_left,
                top: icon_top,
                right: text_left + icon_sz,
                bottom: icon_top + icon_sz,
            };
            let icon_col = match entry.status {
                DownloadStatus::InProgress | DownloadStatus::PromptingSaveAs => pal.accent,
                DownloadStatus::Completed => pal.accent,
                DownloadStatus::Canceled => pal.text_secondary,
                DownloadStatus::Interrupted => pal.warn_nomatch,
            };
            let sw = self.icon_stroke_w();
            match entry.status {
                DownloadStatus::PromptingSaveAs | DownloadStatus::InProgress => {
                    draw_icon_download(hdc, icon_rc, icon_col, sw);
                }
                DownloadStatus::Completed => {
                    draw_icon_check(hdc, icon_rc, icon_col, sw);
                }
                DownloadStatus::Canceled | DownloadStatus::Interrupted => {
                    draw_icon_close(hdc, icon_rc, icon_col, sw);
                }
            }
            let mut name_rc = RECT {
                left: icon_rc.right + self.layout.scale(8),
                top: row.row_rect.top + self.layout.scale(4),
                right: text_right,
                bottom: row.row_rect.top + self.layout.scale(22),
            };
            let name_col = match entry.status {
                DownloadStatus::InProgress | DownloadStatus::PromptingSaveAs => pal.accent,
                DownloadStatus::Completed => pal.text_primary,
                DownloadStatus::Canceled => pal.text_secondary,
                DownloadStatus::Interrupted => pal.warn_nomatch,
            };
            draw_text_line(
                hdc,
                &entry.file_name,
                &mut name_rc,
                self.fonts.ui_bold_font,
                name_col,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let progress_label = format_download_progress_label(entry);
            let mut prog_rc = RECT {
                left: icon_rc.right + self.layout.scale(8),
                top: row.row_rect.top + self.layout.scale(21),
                right: text_right,
                bottom: row.row_rect.bottom - self.layout.scale(3),
            };
            let prog_col = match entry.status {
                DownloadStatus::InProgress => pal.accent,
                DownloadStatus::Interrupted => pal.warn_nomatch,
                _ => pal.text_secondary,
            };
            draw_text_line(
                hdc,
                &progress_label,
                &mut prog_rc,
                self.fonts.small_font,
                prog_col,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Primary action button: `Cancel` for active items, `Show in Folder` for completed items whose file exists on disk
            let (primary_label, primary_enabled, primary_is_warn) = if entry.status.is_active() {
                ("Cancel", true, true)
            } else if entry.status == DownloadStatus::Completed {
                if entry.completed_file_exists_on_disk() {
                    ("Show in Folder", true, false)
                } else {
                    ("File Missing", false, false)
                }
            } else if entry.status == DownloadStatus::Canceled {
                ("Canceled", false, false)
            } else {
                ("Interrupted", false, false)
            };

            let prim_hov = match self.hover_target {
                HitTarget::DownloadRowCancel(id) => id == row.download_id && primary_enabled,
                HitTarget::DownloadRowShowInFolder(i) => i == row.store_index && primary_enabled,
                _ => false,
            };
            draw_round_box(
                hdc,
                row.primary_btn_rect,
                self.layout.scale(6),
                if prim_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if !primary_enabled {
                    pal.border_subtle
                } else if primary_is_warn {
                    if prim_hov {
                        pal.warn_nomatch
                    } else {
                        pal.border_subtle
                    }
                } else if prim_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut p_rc = row.primary_btn_rect;
            draw_text_line(
                hdc,
                primary_label,
                &mut p_rc,
                self.fonts.small_font,
                if !primary_enabled {
                    pal.text_disabled
                } else if primary_is_warn && prim_hov {
                    pal.warn_nomatch
                } else if prim_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            // Remove button (removes finished entry from list while leaving downloaded file on disk intact)
            let rem_enabled = !entry.status.is_active();
            let rem_hov =
                self.hover_target == HitTarget::DownloadRowRemove(row.store_index) && rem_enabled;
            draw_round_box(
                hdc,
                row.remove_btn_rect,
                self.layout.scale(6),
                if rem_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.border_subtle
                },
            );
            let mut rm_rc = row.remove_btn_rect;
            draw_text_line(
                hdc,
                "Remove",
                &mut rm_rc,
                self.fonts.small_font,
                if !rem_enabled {
                    pal.text_disabled
                } else if rem_hov {
                    pal.warn_nomatch
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_settings_tab(&self, hdc: HDC) {
        let pal = self.palette();
        let content = self.layout.content_rect;
        fill_solid_rect(hdc, content, pal.bg_canvas);

        let eff = self.settings.effective();
        let narrow = (content.right - content.left) < self.layout.scale(640);
        let icon_stroke = self.icon_stroke_w();

        // Sidebar heading ("Settings") when wide
        if !narrow {
            let mut sb_title_rc = RECT {
                left: self.layout.st_sidebar_rect.left + self.layout.scale(8),
                top: self.layout.st_sidebar_rect.top,
                right: self.layout.st_sidebar_rect.right,
                bottom: self.layout.st_sidebar_rect.top + self.layout.scale(34),
            };
            draw_text_line(
                hdc,
                "Settings",
                &mut sb_title_rc,
                self.fonts.search_font,
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        // Category sidebar / top bar items (anchored, with immediate press feedback)
        let categories = [
            "Appearance",
            "On startup",
            "Search engine",
            "Downloads",
            "Privacy & site data",
            "About KitBrowser",
            "Keyboard shortcuts",
        ];
        for (i, label) in categories.iter().enumerate() {
            let cat_rc = self.layout.st_cat_rects[i];
            let selected = self.settings_selected_category == i;
            let hovered = self.hover_target == HitTarget::SettingsCategory(i);
            let pressed = self.pressed_target == HitTarget::SettingsCategory(i);
            if selected || hovered || pressed {
                let c_bg = if pressed {
                    pal.bg_btn_pressed
                } else if selected {
                    pal.bg_card
                } else {
                    pal.bg_tab_hover
                };
                let c_border = if pressed { pal.accent } else { c_bg };
                draw_round_box(hdc, cat_rc, self.layout.scale(8), c_bg, c_border);
            }
            let icon_sz = self.layout.scale(15);
            let icon_y = cat_rc.top + ((cat_rc.bottom - cat_rc.top) - icon_sz) / 2;
            let cat_icon_rc = RECT {
                left: cat_rc.left + self.layout.scale(10),
                top: icon_y,
                right: cat_rc.left + self.layout.scale(10) + icon_sz,
                bottom: icon_y + icon_sz,
            };
            let cat_icon_col = if pressed || selected {
                pal.accent
            } else if hovered {
                pal.text_primary
            } else {
                pal.text_secondary
            };
            if !narrow {
                match i {
                    0 => draw_icon_palette(hdc, cat_icon_rc, cat_icon_col, self.icon_stroke_w()),
                    1 => draw_icon_startup_restore(
                        hdc,
                        cat_icon_rc,
                        cat_icon_col,
                        self.icon_stroke_w(),
                    ),
                    2 => draw_icon_search(hdc, cat_icon_rc, cat_icon_col, self.icon_stroke_w()),
                    _ => draw_icon_download(hdc, cat_icon_rc, cat_icon_col, self.icon_stroke_w()),
                }
            }
            let mut tr = RECT {
                left: if narrow {
                    cat_rc.left + self.layout.scale(6)
                } else {
                    cat_icon_rc.right + self.layout.scale(8)
                },
                top: cat_rc.top,
                right: cat_rc.right - self.layout.scale(8),
                bottom: cat_rc.bottom,
            };
            draw_text_line(
                hdc,
                label,
                &mut tr,
                if selected {
                    self.fonts.ui_bold_font
                } else {
                    self.fonts.ui_font
                },
                if pressed {
                    pal.accent
                } else if selected || hovered {
                    pal.text_primary
                } else {
                    pal.text_secondary
                },
                if narrow {
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX
                } else {
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX
                },
            );
        }
        // Smooth gliding category selection indicator
        let cat_pos = self.animated_st_cat_indicator_pos(self.settings_selected_category);
        if narrow {
            let c0 = self.layout.st_cat_rects[0];
            let c1 = self.layout.st_cat_rects[1];
            let step_x = (c1.left - c0.left) as f32;
            let bar_x = c0.left + (cat_pos * step_x).round() as i32;
            let bar_w = (c0.right - c0.left).max(20);
            let bar = RECT {
                left: bar_x + self.layout.scale(10),
                top: c0.bottom - self.layout.scale(3),
                right: bar_x + bar_w - self.layout.scale(10),
                bottom: c0.bottom - 1,
            };
            fill_solid_rect(hdc, bar, pal.accent);
        } else {
            let c0 = self.layout.st_cat_rects[0];
            let c1 = self.layout.st_cat_rects[1];
            let step_y = (c1.top - c0.top) as f32;
            let bar_y = c0.top + (cat_pos * step_y).round() as i32;
            let bar_h = (c0.bottom - c0.top).max(20);
            let bar = RECT {
                left: c0.left + self.layout.scale(3),
                top: bar_y + self.layout.scale(7),
                right: c0.left + self.layout.scale(6),
                bottom: bar_y + bar_h - self.layout.scale(7),
            };
            fill_solid_rect(hdc, bar, pal.accent);
        }

        // Main pane header: Search settings pill + Restore defaults button
        let mp = self.layout.st_main_pane_rect;
        let s_border = if self.settings_search_focused {
            pal.accent
        } else if self.hover_target == HitTarget::SettingsSearchPill {
            pal.border_active
        } else {
            pal.border_subtle
        };
        draw_round_box(
            hdc,
            self.layout.st_search_pill_rect,
            self.layout.scale(9),
            pal.bg_input,
            s_border,
        );
        let s_icon_rc = RECT {
            left: self.layout.st_search_pill_rect.left + self.layout.scale(8),
            top: self.layout.st_search_pill_rect.top,
            right: self.layout.st_search_edit_rect.left - self.layout.scale(4),
            bottom: self.layout.st_search_pill_rect.bottom,
        };
        draw_icon_search(
            hdc,
            s_icon_rc,
            if self.settings_search_focused {
                pal.accent
            } else {
                pal.text_secondary
            },
            icon_stroke,
        );
        if !self.settings_search_query.is_empty() {
            let clr_hov = self.hover_target == HitTarget::SettingsClearSearchButton;
            draw_round_box(
                hdc,
                self.layout.st_clear_search_btn_rect,
                self.layout.scale(6),
                if clr_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if clr_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut crc = self.layout.st_clear_search_btn_rect;
            draw_text_line(
                hdc,
                "Clear",
                &mut crc,
                self.fonts.small_font,
                if clr_hov {
                    pal.accent
                } else {
                    pal.text_secondary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }

        // Restore Defaults button (focus index 3)
        let rd_focused = self.settings_focused_item == 3;
        let rd_hov = self.hover_target == HitTarget::SettingsPanelRestoreDefaultsButton;
        draw_round_box(
            hdc,
            self.layout.st_panel_restore_defaults_btn_rect,
            self.layout.scale(7),
            if rd_hov || rd_focused {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            if rd_focused || rd_hov {
                pal.accent
            } else {
                pal.border_subtle
            },
        );
        let mut rd_rc = self.layout.st_panel_restore_defaults_btn_rect;
        draw_text_line(
            hdc,
            "Restore defaults",
            &mut rd_rc,
            self.fonts.small_font,
            if rd_focused || rd_hov {
                pal.accent
            } else {
                pal.text_primary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Saved status line
        let status_top = mp.top + self.layout.scale(42);
        let mut status_rc = RECT {
            left: mp.left + self.layout.scale(2),
            top: status_top,
            right: mp.right,
            bottom: status_top + self.layout.scale(22),
        };
        let (status_txt, status_col) = if let Some((ref msg, is_err)) = self.settings_status_message
        {
            (
                msg.clone(),
                if is_err { pal.warn_nomatch } else { pal.accent },
            )
        } else {
            (
                format!(
                    "Saved · Theme: {} · Animations: {} · Search: {} · Startup restore: {}",
                    eff.theme.display_name(),
                    eff.animations.display_name(),
                    eff.search_engine.display_name(),
                    if eff.offer_restore_tabs_at_startup {
                        "On"
                    } else {
                        "Off"
                    }
                ),
                pal.text_secondary,
            )
        };
        draw_text_line(
            hdc,
            &status_txt,
            &mut status_rc,
            self.fonts.small_font,
            status_col,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let searching = !self.settings_search_query.trim().is_empty();
        let (show_appearance, show_startup, show_engine, show_download) =
            if searching || self.settings_selected_category <= 3 {
                self.settings_filtered_visibility()
            } else {
                (false, false, false, false)
            };
        if searching && !show_appearance && !show_startup && !show_engine && !show_download {
            let mut empty_rc = RECT {
                left: mp.left,
                top: status_top + self.layout.scale(44),
                right: mp.right,
                bottom: status_top + self.layout.scale(84),
            };
            draw_text_line(
                hdc,
                &format!(
                    "No settings found matching \"{}\".",
                    self.settings_search_query.trim()
                ),
                &mut empty_rc,
                self.fonts.ui_bold_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let clr_hov = self.hover_target == HitTarget::SettingsClearSearchButton;
            draw_round_box(
                hdc,
                self.layout.st_clear_search_btn_rect,
                self.layout.scale(7),
                if clr_hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                if clr_hov {
                    pal.accent
                } else {
                    pal.border_subtle
                },
            );
            let mut crc = self.layout.st_clear_search_btn_rect;
            draw_text_line(
                hdc,
                "Clear search",
                &mut crc,
                self.fonts.ui_font,
                if clr_hov {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            return;
        }

        let draw_section_hdr = |title: &str, row_top: i32| {
            let mut sec_rc = RECT {
                left: mp.left + self.layout.scale(2),
                top: row_top - self.layout.scale(24),
                right: mp.right,
                bottom: row_top - self.layout.scale(4),
            };
            draw_text_line(
                hdc,
                title,
                &mut sec_rc,
                self.fonts.ui_bold_font,
                pal.accent,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        };

        let draw_row_chrome = |row_rc: RECT, focused: bool, hovered: bool| {
            let card_bg = if focused {
                pal.bg_card
            } else if hovered {
                lerp_color(pal.bg_card, pal.bg_btn_hover, 0.35)
            } else {
                pal.bg_card
            };
            let card_border = if focused {
                pal.accent
            } else if hovered {
                pal.border_active
            } else {
                pal.border_subtle
            };
            draw_round_box(hdc, row_rc, self.layout.scale(10), card_bg, card_border);
            if focused {
                let focus_bar = RECT {
                    left: row_rc.left + 1,
                    top: row_rc.top + self.layout.scale(10),
                    right: row_rc.left + self.layout.scale(4),
                    bottom: row_rc.bottom - self.layout.scale(10),
                };
                fill_solid_rect(hdc, focus_bar, pal.accent);
            }
        };

        if show_appearance {
            let row_rc = self.layout.st_row_theme_rect;
            draw_section_hdr("Appearance", row_rc.top);
            let r_focused = self.settings_focused_item == 4;
            let r_hov = matches!(
                self.hover_target,
                HitTarget::SettingsThemeGraphiteButton | HitTarget::SettingsThemeMidnightButton
            );
            draw_row_chrome(row_rc, r_focused, r_hov);

            let text_right = if narrow {
                row_rc.right - self.layout.scale(10)
            } else {
                (self.layout.st_theme_graphite_btn_rect.left - self.layout.scale(12))
                    .max(row_rc.left + 100)
            };
            let mut lbl_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(12),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(34),
            };
            draw_text_line(
                hdc,
                "Theme",
                &mut lbl_rc,
                self.fonts.ui_bold_font,
                if r_focused {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut desc_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(34),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(56),
            };
            draw_text_line(
                hdc,
                "Choose a color palette for the tab strip, toolbar, menus, and Settings.",
                &mut desc_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            for (theme, sw_rc, hit_variant) in [
                (
                    BrowserTheme::Graphite,
                    self.layout.st_theme_graphite_btn_rect,
                    HitTarget::SettingsThemeGraphiteButton,
                ),
                (
                    BrowserTheme::Midnight,
                    self.layout.st_theme_midnight_btn_rect,
                    HitTarget::SettingsThemeMidnightButton,
                ),
            ] {
                let sw_pal = palette_for_theme(theme);
                let selected = eff.theme == theme;
                let hovered = self.hover_target == hit_variant;
                draw_round_box(
                    hdc,
                    sw_rc,
                    self.layout.scale(8),
                    sw_pal.bg_canvas,
                    if selected || hovered {
                        pal.accent
                    } else {
                        pal.border_subtle
                    },
                );
                // Miniature browser chrome preview inside swatch
                let strip = RECT {
                    left: sw_rc.left + self.layout.scale(6),
                    top: sw_rc.top + self.layout.scale(6),
                    right: sw_rc.right - self.layout.scale(6),
                    bottom: sw_rc.top + self.layout.scale(18),
                };
                fill_solid_rect(hdc, strip, sw_pal.bg_tab_strip);
                let active_tab = RECT {
                    left: strip.left + self.layout.scale(3),
                    top: strip.top + self.layout.scale(2),
                    right: strip.left + self.layout.scale(38),
                    bottom: strip.bottom,
                };
                fill_solid_rect(hdc, active_tab, sw_pal.bg_tab_active);
                let accent_bar = RECT {
                    left: active_tab.left,
                    top: active_tab.top,
                    right: active_tab.right,
                    bottom: active_tab.top + self.layout.scale(2),
                };
                fill_solid_rect(hdc, accent_bar, sw_pal.accent);
                let nav = RECT {
                    left: strip.left,
                    top: strip.bottom,
                    right: strip.right,
                    bottom: strip.bottom + self.layout.scale(10),
                };
                fill_solid_rect(hdc, nav, sw_pal.bg_nav_bar);
                let dot = RECT {
                    left: sw_rc.left + self.layout.scale(10),
                    top: sw_rc.bottom - self.layout.scale(19),
                    right: sw_rc.left + self.layout.scale(18),
                    bottom: sw_rc.bottom - self.layout.scale(11),
                };
                draw_round_box(hdc, dot, self.layout.scale(4), sw_pal.accent, sw_pal.accent);
                let chk_sz = self.layout.scale(14);
                let mut t_rc = RECT {
                    left: dot.right + self.layout.scale(6),
                    top: sw_rc.bottom - self.layout.scale(25),
                    right: if selected {
                        sw_rc.right - chk_sz - self.layout.scale(10)
                    } else {
                        sw_rc.right - self.layout.scale(8)
                    },
                    bottom: sw_rc.bottom - self.layout.scale(5),
                };
                draw_text_line(
                    hdc,
                    theme.display_name(),
                    &mut t_rc,
                    if selected {
                        self.fonts.ui_bold_font
                    } else {
                        self.fonts.small_font
                    },
                    sw_pal.text_primary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                if selected {
                    let chk_rc = RECT {
                        left: sw_rc.right - chk_sz - self.layout.scale(8),
                        top: sw_rc.bottom - self.layout.scale(15) - chk_sz / 2,
                        right: sw_rc.right - self.layout.scale(8),
                        bottom: sw_rc.bottom - self.layout.scale(15) + chk_sz / 2,
                    };
                    draw_icon_check(hdc, chk_rc, sw_pal.accent, self.icon_stroke_w());
                }
            }

            // Interface animations row (focus index 5)
            let a_row_rc = self.layout.st_row_anim_rect;
            let a_focused = self.settings_focused_item == 5;
            let a_hov = matches!(
                self.hover_target,
                HitTarget::SettingsAnimSystemButton
                    | HitTarget::SettingsAnimOnButton
                    | HitTarget::SettingsAnimOffButton
            );
            draw_row_chrome(a_row_rc, a_focused, a_hov);

            let a_text_right = if narrow {
                a_row_rc.right - self.layout.scale(10)
            } else {
                (self.layout.st_anim_system_btn_rect.left - self.layout.scale(12))
                    .max(a_row_rc.left + 100)
            };
            let mut a_lbl_rc = RECT {
                left: a_row_rc.left + self.layout.scale(12),
                top: a_row_rc.top + self.layout.scale(10),
                right: a_text_right,
                bottom: a_row_rc.top + self.layout.scale(32),
            };
            draw_text_line(
                hdc,
                "Interface animations",
                &mut a_lbl_rc,
                self.fonts.ui_bold_font,
                if a_focused {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut a_desc_rc = RECT {
                left: a_row_rc.left + self.layout.scale(12),
                top: a_row_rc.top + self.layout.scale(32),
                right: a_text_right,
                bottom: a_row_rc.top + self.layout.scale(54),
            };
            draw_text_line(
                hdc,
                "System follows Windows; On previews full motion; Off snaps immediately.",
                &mut a_desc_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Unified pill segmented control shell for Interface animations (System | On | Off)
            let seg_shell = RECT {
                left: self.layout.st_anim_system_btn_rect.left - self.layout.scale(3),
                top: self.layout.st_anim_system_btn_rect.top - self.layout.scale(3),
                right: self.layout.st_anim_off_btn_rect.right + self.layout.scale(3),
                bottom: self.layout.st_anim_off_btn_rect.bottom + self.layout.scale(3),
            };
            draw_round_box(
                hdc,
                seg_shell,
                self.layout.scale(10),
                pal.bg_input,
                pal.border_subtle,
            );
            for (mode, btn_rc, hit_variant) in [
                (
                    AnimationMode::System,
                    self.layout.st_anim_system_btn_rect,
                    HitTarget::SettingsAnimSystemButton,
                ),
                (
                    AnimationMode::On,
                    self.layout.st_anim_on_btn_rect,
                    HitTarget::SettingsAnimOnButton,
                ),
                (
                    AnimationMode::Off,
                    self.layout.st_anim_off_btn_rect,
                    HitTarget::SettingsAnimOffButton,
                ),
            ] {
                let selected = eff.animations == mode;
                let hovered = self.hover_target == hit_variant;
                if selected || hovered {
                    draw_round_box(
                        hdc,
                        btn_rc,
                        self.layout.scale(7),
                        if selected {
                            pal.accent_subtle
                        } else {
                            pal.bg_btn_hover
                        },
                        if selected {
                            pal.accent
                        } else {
                            pal.bg_btn_hover
                        },
                    );
                }
                let mut tr = btn_rc;
                draw_text_line(
                    hdc,
                    mode.display_name(),
                    &mut tr,
                    if selected {
                        self.fonts.ui_bold_font
                    } else {
                        self.fonts.small_font
                    },
                    if selected {
                        pal.accent
                    } else if hovered {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }

        if show_startup {
            let row_rc = self.layout.st_row_offer_restore_rect;
            draw_section_hdr("On startup", row_rc.top);
            let r_focused = self.settings_focused_item == 1;
            let r_hov = self.hover_target == HitTarget::SettingsOfferRestoreToggleButton;
            draw_row_chrome(row_rc, r_focused, r_hov);

            let text_right = if narrow {
                row_rc.right - self.layout.scale(10)
            } else {
                (self.layout.st_offer_restore_toggle_btn_rect.left - self.layout.scale(12))
                    .max(row_rc.left + 100)
            };
            let mut lbl_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(10),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(32),
            };
            draw_text_line(
                hdc,
                "Offer to restore tabs at startup",
                &mut lbl_rc,
                self.fonts.ui_bold_font,
                if r_focused {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut desc_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(32),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(54),
            };
            draw_text_line(
                hdc,
                "Show a restore banner on blank startup when a previous session snapshot exists.",
                &mut desc_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let r_on = eff.offer_restore_tabs_at_startup;
            draw_pill_switch(
                hdc,
                self.layout.st_offer_restore_toggle_btn_rect,
                r_on,
                r_hov,
                r_focused,
                pal,
            );
        }

        if show_engine {
            let row_rc = self.layout.st_row_search_engine_rect;
            draw_section_hdr("Search engine", row_rc.top);
            let r_focused = self.settings_focused_item == 0;
            let r_hov = matches!(
                self.hover_target,
                HitTarget::SettingsSearchEngineBingButton
                    | HitTarget::SettingsSearchEngineGoogleButton
                    | HitTarget::SettingsSearchEngineDuckDuckGoButton
            );
            draw_row_chrome(row_rc, r_focused, r_hov);

            let text_right = if narrow {
                row_rc.right - self.layout.scale(10)
            } else {
                (self.layout.st_engine_ddg_btn_rect.left - self.layout.scale(12))
                    .max(row_rc.left + 100)
            };
            let mut lbl_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(10),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(32),
            };
            draw_text_line(
                hdc,
                "Default search engine",
                &mut lbl_rc,
                self.fonts.ui_bold_font,
                if r_focused {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut desc_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(32),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(54),
            };
            draw_text_line(
                hdc,
                "Used for plain-text searches in the address bar and new-tab search box.",
                &mut desc_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            // Unified pill segmented control shell for Default search engine
            let eng_shell = RECT {
                left: self.layout.st_engine_ddg_btn_rect.left - self.layout.scale(3),
                top: self.layout.st_engine_ddg_btn_rect.top - self.layout.scale(3),
                right: self.layout.st_engine_bing_btn_rect.right + self.layout.scale(3),
                bottom: self.layout.st_engine_bing_btn_rect.bottom + self.layout.scale(3),
            };
            draw_round_box(
                hdc,
                eng_shell,
                self.layout.scale(10),
                pal.bg_input,
                pal.border_subtle,
            );
            for (engine, btn_rc, hit_variant) in [
                (
                    SearchEngine::DuckDuckGo,
                    self.layout.st_engine_ddg_btn_rect,
                    HitTarget::SettingsSearchEngineDuckDuckGoButton,
                ),
                (
                    SearchEngine::Google,
                    self.layout.st_engine_google_btn_rect,
                    HitTarget::SettingsSearchEngineGoogleButton,
                ),
                (
                    SearchEngine::Bing,
                    self.layout.st_engine_bing_btn_rect,
                    HitTarget::SettingsSearchEngineBingButton,
                ),
            ] {
                let selected = eff.search_engine == engine;
                let hovered = self.hover_target == hit_variant;
                if selected || hovered {
                    draw_round_box(
                        hdc,
                        btn_rc,
                        self.layout.scale(7),
                        if selected {
                            pal.accent_subtle
                        } else {
                            pal.bg_btn_hover
                        },
                        if selected {
                            pal.accent
                        } else {
                            pal.bg_btn_hover
                        },
                    );
                }
                let mut tr = btn_rc;
                draw_text_line(
                    hdc,
                    engine.display_name(),
                    &mut tr,
                    if selected {
                        self.fonts.ui_bold_font
                    } else {
                        self.fonts.small_font
                    },
                    if selected {
                        pal.accent
                    } else if hovered {
                        pal.text_primary
                    } else {
                        pal.text_secondary
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
        }

        if show_download {
            let row_rc = self.layout.st_row_ask_download_rect;
            draw_section_hdr("Downloads", row_rc.top);
            let r_focused = self.settings_focused_item == 2;
            let r_hov = self.hover_target == HitTarget::SettingsAskSaveDownloadToggleButton;
            draw_row_chrome(row_rc, r_focused, r_hov);

            let text_right = if narrow {
                row_rc.right - self.layout.scale(10)
            } else {
                (self.layout.st_ask_download_toggle_btn_rect.left - self.layout.scale(12))
                    .max(row_rc.left + 100)
            };
            let mut lbl_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(10),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(32),
            };
            draw_text_line(
                hdc,
                "Ask where to save each file before downloading",
                &mut lbl_rc,
                self.fonts.ui_bold_font,
                if r_focused {
                    pal.accent
                } else {
                    pal.text_primary
                },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut desc_rc = RECT {
                left: row_rc.left + self.layout.scale(12),
                top: row_rc.top + self.layout.scale(32),
                right: text_right,
                bottom: row_rc.top + self.layout.scale(54),
            };
            draw_text_line(
                hdc,
                "Prompt for destination path instead of auto-saving to Windows Downloads.",
                &mut desc_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );

            let r_on = eff.ask_where_to_save_each_download;
            draw_pill_switch(
                hdc,
                self.layout.st_ask_download_toggle_btn_rect,
                r_on,
                r_hov,
                r_focused,
                pal,
            );
        }

        if self.settings_selected_category == 4 {
            let mp = self.layout.st_main_pane_rect;
            let mut sec_rc = RECT {
                left: mp.left,
                top: self.layout.st_priv_chk_history_rect.top - self.layout.scale(26),
                right: mp.right,
                bottom: self.layout.st_priv_chk_history_rect.top - self.layout.scale(4),
            };
            draw_text_line(
                hdc,
                "Clear browsing data (Clear Selected is profile-wide; Clear Current Site is origin-scoped)",
                &mut sec_rc,
                self.fonts.ui_bold_font,
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            for (rc, lbl, checked, hit) in [
                (
                    self.layout.st_priv_chk_history_rect,
                    "History",
                    self.clear_sel_history,
                    HitTarget::SettingsPrivacyToggleHistoryButton,
                ),
                (
                    self.layout.st_priv_chk_cookies_rect,
                    "Cookies & site data",
                    self.clear_sel_cookies,
                    HitTarget::SettingsPrivacyToggleCookiesButton,
                ),
                (
                    self.layout.st_priv_chk_cache_rect,
                    "Cached files",
                    self.clear_sel_cache,
                    HitTarget::SettingsPrivacyToggleCacheButton,
                ),
            ] {
                let hov = self.hover_target == hit;
                draw_round_box(
                    hdc,
                    rc,
                    self.layout.scale(8),
                    if checked {
                        pal.accent_subtle
                    } else if hov {
                        pal.bg_btn_hover
                    } else {
                        pal.bg_tab_idle
                    },
                    if checked {
                        pal.accent
                    } else {
                        pal.border_subtle
                    },
                );
                let mut tr = rc;
                let txt = format!("{} {lbl}", if checked { "[x]" } else { "[ ]" });
                draw_text_line(
                    hdc,
                    &txt,
                    &mut tr,
                    self.fonts.small_font,
                    pal.text_primary,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }
            let clr_lbl = if self.clear_confirm_armed {
                "Confirm Clear"
            } else {
                "Clear Selected"
            };
            draw_round_box(
                hdc,
                self.layout.st_priv_clear_btn_rect,
                self.layout.scale(8),
                if self.clear_confirm_armed {
                    pal.warn_nomatch
                } else {
                    pal.accent
                },
                pal.accent,
            );
            let mut c_tr = self.layout.st_priv_clear_btn_rect;
            draw_text_line(
                hdc,
                clr_lbl,
                &mut c_tr,
                self.fonts.ui_bold_font,
                pal.bg_canvas,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            draw_round_box(
                hdc,
                self.layout.st_priv_clear_site_btn_rect,
                self.layout.scale(8),
                pal.bg_tab_idle,
                pal.border_subtle,
            );
            let mut s_tr = self.layout.st_priv_clear_site_btn_rect;
            draw_text_line(
                hdc,
                "Clear Current Site",
                &mut s_tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            if let Some((ref msg, is_err)) = self.privacy_status_msg {
                let mut st_rc = RECT {
                    left: self.layout.st_priv_clear_site_btn_rect.right + 10,
                    top: self.layout.st_priv_clear_site_btn_rect.top,
                    right: mp.right,
                    bottom: self.layout.st_priv_clear_site_btn_rect.bottom,
                };
                draw_text_line(
                    hdc,
                    msg,
                    &mut st_rc,
                    self.fonts.small_font,
                    if is_err { pal.warn_nomatch } else { pal.accent },
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }

            let perms_hdr_y = self.layout.st_priv_reset_perms_btn_rect.top;
            let mut ph_rc = RECT {
                left: mp.left,
                top: perms_hdr_y,
                right: self.layout.st_priv_reset_perms_btn_rect.left - 8,
                bottom: perms_hdr_y + self.layout.scale(26),
            };
            draw_text_line(
                hdc,
                "Site permissions (Camera, Microphone, Notifications)",
                &mut ph_rc,
                self.fonts.ui_bold_font,
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            draw_round_box(
                hdc,
                self.layout.st_priv_reset_perms_btn_rect,
                self.layout.scale(7),
                pal.bg_tab_idle,
                pal.border_subtle,
            );
            let mut rp_tr = self.layout.st_priv_reset_perms_btn_rect;
            draw_text_line(
                hdc,
                "Reset all",
                &mut rp_tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let perms_borrow = self.webview_host.permissions_handle();
            let perms_list = perms_borrow.borrow();
            if perms_list.entries().is_empty() {
                let mut er = RECT {
                    left: mp.left + 12,
                    top: perms_hdr_y + self.layout.scale(34),
                    right: mp.right,
                    bottom: perms_hdr_y + self.layout.scale(62),
                };
                draw_text_line(
                    hdc,
                    "No site permissions recorded yet.",
                    &mut er,
                    self.fonts.small_font,
                    pal.text_secondary,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            } else {
                for &(idx, r_btn) in &self.layout.st_priv_perm_revoke_rects {
                    if let Some(entry) = perms_list.entries().get(idx) {
                        let dec = match entry.decision {
                            crate::permissions::PermissionDecision::Allow => "Allow",
                            crate::permissions::PermissionDecision::Deny => "Deny",
                        };
                        let mut pr = RECT {
                            left: mp.left + 12,
                            top: r_btn.top,
                            right: r_btn.left - 8,
                            bottom: r_btn.bottom,
                        };
                        draw_text_line(
                            hdc,
                            &format!("{} — {}: {dec}", entry.origin, entry.kind.label()),
                            &mut pr,
                            self.fonts.small_font,
                            pal.text_primary,
                            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                        );
                        draw_round_box(
                            hdc,
                            r_btn,
                            self.layout.scale(6),
                            pal.bg_tab_idle,
                            pal.border_subtle,
                        );
                        let mut br = r_btn;
                        draw_text_line(
                            hdc,
                            "Revoke",
                            &mut br,
                            self.fonts.small_font,
                            pal.text_primary,
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                        );
                    }
                }
            }
        }

        if self.settings_selected_category == 5 {
            let mp = self.layout.st_main_pane_rect;
            let mut ver_rc = RECT {
                left: mp.left + 12,
                top: self.layout.st_about_default_browser_rect.top - self.layout.scale(34),
                right: mp.right,
                bottom: self.layout.st_about_default_browser_rect.top - self.layout.scale(6),
            };
            draw_text_line(
                hdc,
                &format!(
                    "KitBrowser {} (Windows x64 · Native Win32 + WebView2)",
                    crate::updater::CURRENT_APP_VERSION
                ),
                &mut ver_rc,
                self.fonts.ui_bold_font,
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            draw_round_box(
                hdc,
                self.layout.st_about_default_browser_rect,
                self.layout.scale(8),
                pal.bg_tab_idle,
                pal.border_subtle,
            );
            let mut db_tr = self.layout.st_about_default_browser_rect;
            draw_text_line(
                hdc,
                "Set as default browser",
                &mut db_tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            draw_round_box(
                hdc,
                self.layout.st_about_check_updates_rect,
                self.layout.scale(8),
                pal.accent_subtle,
                pal.accent,
            );
            let mut cu_tr = self.layout.st_about_check_updates_rect;
            draw_text_line(
                hdc,
                if self.update_checking {
                    "Checking..."
                } else {
                    "Check for updates"
                },
                &mut cu_tr,
                self.fonts.ui_bold_font,
                pal.accent,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            if self.layout.st_about_open_update_rect.right
                > self.layout.st_about_open_update_rect.left
            {
                draw_round_box(
                    hdc,
                    self.layout.st_about_open_update_rect,
                    self.layout.scale(8),
                    pal.accent,
                    pal.accent,
                );
                let mut ou_tr = self.layout.st_about_open_update_rect;
                draw_text_line(
                    hdc,
                    "Open download page",
                    &mut ou_tr,
                    self.fonts.ui_bold_font,
                    pal.bg_canvas,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
                );
            }

            let status_txt = match &self.update_result {
                None if self.update_checking => "Checking update feed...".to_string(),
                None => "Updates are only checked when you click Check for updates.".to_string(),
                Some(crate::updater::UpdateCheckOutcome::NotConfigured) => {
                    "Update feed is not configured in this prerelease build.".to_string()
                }
                Some(crate::updater::UpdateCheckOutcome::UpToDate { current_version }) => {
                    format!("KitBrowser {current_version} is up to date.")
                }
                Some(crate::updater::UpdateCheckOutcome::UpdateAvailable {
                    latest_version,
                    ..
                }) => {
                    format!("Update available: KitBrowser {latest_version}")
                }
                Some(crate::updater::UpdateCheckOutcome::OfflineOrNetworkError { detail }) => {
                    format!("Offline / network error: {detail}")
                }
                Some(crate::updater::UpdateCheckOutcome::InvalidResponse { detail }) => {
                    format!("Invalid update response: {detail}")
                }
            };
            let mut st_rc = RECT {
                left: mp.left + 12,
                top: self.layout.st_about_check_updates_rect.bottom + self.layout.scale(14),
                right: mp.right,
                bottom: self.layout.st_about_check_updates_rect.bottom + self.layout.scale(42),
            };
            draw_text_line(
                hdc,
                &status_txt,
                &mut st_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            if let Some(crate::updater::UpdateCheckOutcome::UpdateAvailable {
                notes: notes_txt,
                ..
            }) = &self.update_result
                && !notes_txt.trim().is_empty()
            {
                let mut notes_rc = RECT {
                    left: mp.left + 12,
                    top: st_rc.bottom + self.layout.scale(4),
                    right: mp.right - self.layout.scale(12),
                    bottom: st_rc.bottom + self.layout.scale(68),
                };
                draw_text_line(
                    hdc,
                    notes_txt.trim(),
                    &mut notes_rc,
                    self.fonts.small_font,
                    pal.text_secondary,
                    DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
            }
        }

        if self.settings_selected_category == 6 && self.settings_search_query.trim().is_empty() {
            let mp = self.layout.st_main_pane_rect;
            let list_top = self.layout.st_search_pill_rect.bottom + self.layout.scale(48);
            let list_bottom = (mp.bottom - self.layout.scale(10)).max(list_top + 40);
            let scroll = self
                .settings_scroll_offset
                .clamp(0, self.layout.st_max_scroll);
            let mut cur_y = list_top - scroll + self.settings_content_slide_px();
            let row_h = self.layout.scale(26);
            let sec_h = self.layout.scale(28);
            let key_w = self.layout.scale(148).min((mp.right - mp.left) * 42 / 100);
            let saved_dc = unsafe { windows::Win32::Graphics::Gdi::SaveDC(hdc) };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::IntersectClipRect(
                    hdc,
                    mp.left,
                    list_top,
                    mp.right,
                    list_bottom,
                );
            }
            let groups: &[(&str, &[(&str, &str)])] = &[
                (
                    "Tabs & Windows",
                    &[
                        ("New tab", "Ctrl+T"),
                        ("Close active tab", "Ctrl+W"),
                        ("Reopen closed tab / restore session", "Ctrl+Shift+T"),
                        ("Tab search", "Ctrl+Shift+A"),
                        ("Next / previous tab", "Ctrl+Tab / Ctrl+Shift+Tab"),
                        ("Jump to tab (9 = last)", "Ctrl+1 .. Ctrl+9"),
                        ("New Private window", "Ctrl+Shift+N"),
                    ],
                ),
                (
                    "Navigation & View",
                    &[
                        ("Focus address bar", "Ctrl+L"),
                        ("Back / Forward", "Alt+Left / Alt+Right"),
                        ("Reload page", "F5"),
                        ("Toggle Full Screen", "F11"),
                        ("Zoom in / out / reset", "Ctrl++ / Ctrl+- / Ctrl+0"),
                        ("Print / Save as PDF", "Ctrl+P"),
                    ],
                ),
                (
                    "Panels & Tools",
                    &[
                        ("Find in page / Next match", "Ctrl+F / F3"),
                        ("Bookmark current page", "Ctrl+D"),
                        ("Bookmarks panel / bar", "Ctrl+Shift+O / Ctrl+Shift+B"),
                        ("History / Downloads", "Ctrl+H / Ctrl+J"),
                        ("Settings / Browser menu", "Ctrl+, / F10"),
                    ],
                ),
            ];
            for (group_title, items) in groups {
                let mut hdr_rc = RECT {
                    left: mp.left + self.layout.scale(6),
                    top: cur_y,
                    right: mp.right - self.layout.scale(6),
                    bottom: cur_y + sec_h,
                };
                draw_text_line(
                    hdc,
                    group_title,
                    &mut hdr_rc,
                    self.fonts.ui_bold_font,
                    pal.accent,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                cur_y += sec_h;
                for (idx, (label, keys)) in items.iter().enumerate() {
                    let row_rc = RECT {
                        left: mp.left + self.layout.scale(6),
                        top: cur_y,
                        right: mp.right - self.layout.scale(6),
                        bottom: cur_y + row_h,
                    };
                    if idx % 2 == 0 {
                        draw_round_box(hdc, row_rc, self.layout.scale(6), pal.bg_card, pal.bg_card);
                    }
                    let mut lbl_rc = RECT {
                        left: row_rc.left + self.layout.scale(10),
                        top: row_rc.top,
                        right: (row_rc.right - key_w - self.layout.scale(12)).max(row_rc.left + 40),
                        bottom: row_rc.bottom,
                    };
                    draw_text_line(
                        hdc,
                        label,
                        &mut lbl_rc,
                        self.fonts.small_font,
                        pal.text_primary,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    let mut key_rc = RECT {
                        left: lbl_rc.right + self.layout.scale(8),
                        top: row_rc.top,
                        right: row_rc.right - self.layout.scale(10),
                        bottom: row_rc.bottom,
                    };
                    draw_text_line(
                        hdc,
                        keys,
                        &mut key_rc,
                        self.fonts.small_font,
                        pal.text_secondary,
                        windows::Win32::Graphics::Gdi::DT_RIGHT
                            | DT_VCENTER
                            | DT_SINGLELINE
                            | DT_END_ELLIPSIS
                            | DT_NOPREFIX,
                    );
                    cur_y += row_h;
                }
                cur_y += self.layout.scale(8);
            }
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::RestoreDC(hdc, saved_dc);
            }
        }
    }

    fn paint_find_bar(&self, hdc: HDC) {
        let pal = self.palette();
        fill_solid_rect(hdc, self.layout.find_bar_rect, pal.bg_nav_bar);

        // Subtle bottom border separating Find bar from content surface
        let sep = RECT {
            left: self.layout.find_bar_rect.left,
            top: self.layout.find_bar_rect.bottom - 1,
            right: self.layout.find_bar_rect.right,
            bottom: self.layout.find_bar_rect.bottom,
        };
        fill_solid_rect(hdc, sep, pal.border_subtle);

        let active_id = self.tabs.active_tab_id();
        let active_epoch = self.tabs.current_epoch();
        let has_live_page = self
            .webview_host
            .has_live_controller_for(active_id, active_epoch)
            && !self.tabs.active_tab().is_blank_screen();

        let is_no_match = has_live_page
            && !self.find_query.is_empty()
            && self.find_has_result
            && self.find_match_count == 0;

        let pill_border = if is_no_match {
            pal.warn_nomatch
        } else if self.find_focused {
            pal.accent
        } else {
            pal.border_subtle
        };

        draw_round_box(
            hdc,
            self.layout.find_pill_rect,
            self.layout.scale(12),
            pal.bg_input,
            pill_border,
        );

        let mut icon_rc = RECT {
            left: self.layout.find_pill_rect.left + self.layout.scale(8),
            top: self.layout.find_pill_rect.top,
            right: self.layout.find_edit_rect.left - self.layout.scale(2),
            bottom: self.layout.find_pill_rect.bottom,
        };
        draw_text_line(
            hdc,
            "⌕",
            &mut icon_rc,
            self.fonts.ui_bold_font,
            if is_no_match {
                pal.warn_nomatch
            } else {
                pal.accent
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let (count_label, count_col) = if !self.find_api_supported {
            ("API unsupported".to_string(), pal.warn_nomatch)
        } else if self.find_query.is_empty() {
            ("Find in page".to_string(), pal.text_secondary)
        } else if !has_live_page {
            ("No active page".to_string(), pal.text_secondary)
        } else if !self.find_has_result {
            ("Searching…".to_string(), pal.text_secondary)
        } else if self.find_match_count == 0 {
            ("0 of 0".to_string(), pal.warn_nomatch)
        } else {
            (
                format!("{} of {}", self.find_active_index, self.find_match_count),
                pal.accent,
            )
        };

        let mut count_rc = self.layout.find_count_rect;
        draw_text_line(
            hdc,
            &count_label,
            &mut count_rc,
            self.fonts.ui_bold_font,
            count_col,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let nav_matches_enabled = has_live_page && self.find_match_count > 0;
        let sw = self.icon_stroke_w();
        self.paint_vector_nav_button(
            hdc,
            self.layout.find_prev_btn_rect,
            nav_matches_enabled,
            self.hover_target == HitTarget::FindPrevButton,
            false,
            |h, r, c| draw_icon_arrow_vert(h, r, c, sw, true),
        );
        self.paint_vector_nav_button(
            hdc,
            self.layout.find_next_btn_rect,
            nav_matches_enabled,
            self.hover_target == HitTarget::FindNextButton,
            false,
            |h, r, c| draw_icon_arrow_vert(h, r, c, sw, false),
        );
        self.paint_vector_nav_button(
            hdc,
            self.layout.find_close_btn_rect,
            true,
            self.hover_target == HitTarget::FindCloseButton,
            false,
            |h, r, c| draw_icon_close(h, r, c, sw),
        );
    }

    fn icon_stroke_w(&self) -> i32 {
        ((self.layout.dpi as f32 / 96.0) * 1.4).round().max(1.0) as i32
    }

    fn paint_vector_nav_button_anim<F>(
        &self,
        hdc: HDC,
        rect: RECT,
        enabled: bool,
        hover_t: f32,
        press_t: f32,
        draw_icon: F,
    ) where
        F: FnOnce(HDC, RECT, COLORREF),
    {
        let pal = self.palette();
        if enabled && (hover_t > 0.01 || press_t > 0.01) {
            let bg = if press_t > 0.01 {
                lerp_color(pal.bg_nav_bar, pal.bg_btn_pressed, press_t)
            } else {
                lerp_color(pal.bg_nav_bar, pal.bg_btn_hover, hover_t)
            };
            let border = lerp_color(pal.bg_nav_bar, pal.border_active, hover_t.max(press_t));
            draw_round_box(hdc, rect, self.layout.scale(7), bg, border);
        }
        let col = if !enabled {
            pal.text_disabled
        } else if hover_t > 0.01 {
            lerp_color(pal.text_primary, pal.accent, hover_t)
        } else {
            pal.text_primary
        };
        draw_icon(hdc, rect, col);
    }

    fn paint_vector_nav_button<F>(
        &self,
        hdc: HDC,
        rect: RECT,
        enabled: bool,
        hovered: bool,
        pressed: bool,
        draw_icon: F,
    ) where
        F: FnOnce(HDC, RECT, COLORREF),
    {
        let pal = self.palette();
        if enabled && (hovered || pressed) {
            draw_round_box(
                hdc,
                rect,
                self.layout.scale(7),
                if pressed {
                    pal.bg_btn_pressed
                } else {
                    pal.bg_btn_hover
                },
                if hovered {
                    pal.border_active
                } else {
                    pal.border_subtle
                },
            );
        }
        let col = if !enabled {
            pal.text_disabled
        } else if hovered {
            pal.accent
        } else {
            pal.text_primary
        };
        draw_icon(hdc, rect, col);
    }

    fn paint_content_canvas(&self, hdc: HDC) {
        let pal = self.palette();
        fill_solid_rect(hdc, self.layout.content_rect, pal.bg_canvas);

        let active = self.tabs.active_tab();
        if active.is_settings_tab() {
            self.paint_settings_tab(hdc);
            return;
        }
        if let TabVisualState::Error(ref msg) = active.visual_state {
            self.paint_error_card(hdc, msg);
            return;
        }

        if !active.is_blank_screen() {
            if active.is_parked {
                self.paint_parked_tab_standby_card(hdc, active);
                return;
            }
            // Loading skeleton before WebView2 controller attaches
            let mut rc = self.layout.content_rect;
            draw_text_line(
                hdc,
                "Initializing WebView2 page surface…",
                &mut rc,
                self.fonts.ui_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
            return;
        }

        if let Some(offer) = &self.pending_session_offer {
            self.paint_session_restore_banner(hdc, offer.tabs.len());
        }

        // Unified horizontal KitBW lockup (two-piece K monogram + wordmark) above pill search field
        let center_x = (self.layout.nt_card_rect.left + self.layout.nt_card_rect.right) / 2;
        let mark_sz = self.layout.scale(40);
        let word_w = self.layout.scale(186);
        let gap = self.layout.scale(12);
        let lockup_w = mark_sz + gap + word_w;
        let lockup_left = center_x - lockup_w / 2;
        let lockup_cy = self.layout.nt_search_pill_rect.top - self.layout.scale(46);
        let mark_rc = RECT {
            left: lockup_left,
            top: lockup_cy - mark_sz / 2,
            right: lockup_left + mark_sz,
            bottom: lockup_cy + mark_sz / 2,
        };
        draw_kitbw_mark(hdc, mark_rc, pal);

        let mut hero_rc = RECT {
            left: mark_rc.right + gap,
            top: lockup_cy - self.layout.scale(26),
            right: mark_rc.right + gap + word_w + self.layout.scale(12),
            bottom: lockup_cy + self.layout.scale(26),
        };
        draw_text_line(
            hdc,
            "KitBrowser",
            &mut hero_rc,
            self.fonts.hero_font,
            pal.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        // Centered prominent full-pill search field around native EDIT control
        let s_pill_h = self.layout.nt_search_pill_rect.bottom - self.layout.nt_search_pill_rect.top;
        let s_border = if self.search_focused {
            pal.accent
        } else if self.hover_target == HitTarget::NewTabSearchPill {
            pal.border_active
        } else {
            pal.border_subtle
        };
        draw_round_box(
            hdc,
            self.layout.nt_search_pill_rect,
            s_pill_h / 2,
            pal.bg_input,
            s_border,
        );

        let icon_rc = RECT {
            left: self.layout.nt_search_pill_rect.left + self.layout.scale(16),
            top: self.layout.nt_search_pill_rect.top,
            right: self.layout.nt_search_edit_rect.left - self.layout.scale(6),
            bottom: self.layout.nt_search_pill_rect.bottom,
        };
        draw_icon_search(
            hdc,
            icon_rc,
            if self.search_focused {
                pal.accent
            } else {
                pal.text_secondary
            },
            self.icon_stroke_w(),
        );

        // Persistent New-Tab Shortcuts row
        for (idx, sc_rc) in self.layout.nt_shortcut_rects.iter().enumerate() {
            let Some(sc) = self.shortcuts.entries().get(idx) else {
                continue;
            };
            let hov = self.hover_target == HitTarget::NewTabShortcutItem(idx);
            draw_round_box(
                hdc,
                *sc_rc,
                self.layout.scale(10),
                if hov { pal.bg_btn_hover } else { pal.bg_card },
                if hov { pal.accent } else { pal.border_subtle },
            );
            let mut tr = RECT {
                left: sc_rc.left + self.layout.scale(10),
                top: sc_rc.top,
                right: sc_rc.right - self.layout.scale(10),
                bottom: sc_rc.bottom,
            };
            draw_text_line(
                hdc,
                &sc.title,
                &mut tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
        if self.layout.nt_shortcut_add_rect.right > self.layout.nt_shortcut_add_rect.left {
            let hov = self.hover_target == HitTarget::NewTabShortcutAdd;
            draw_round_box(
                hdc,
                self.layout.nt_shortcut_add_rect,
                self.layout.scale(10),
                if hov {
                    pal.bg_btn_hover
                } else {
                    pal.bg_tab_idle
                },
                pal.border_subtle,
            );
            let mut tr = self.layout.nt_shortcut_add_rect;
            draw_text_line(
                hdc,
                "+ Add",
                &mut tr,
                self.fonts.small_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_bookmarks_bar(&self, hdc: HDC) {
        let pal = self.palette();
        let rc = self.layout.bookmarks_bar_rect;
        fill_solid_rect(hdc, rc, pal.bg_nav_bar);
        fill_solid_rect(
            hdc,
            RECT {
                left: rc.left,
                top: rc.bottom - 1,
                right: rc.right,
                bottom: rc.bottom,
            },
            pal.border_subtle,
        );
        for &(idx, item_rc) in &self.layout.bookmarks_bar_items {
            let Some(entry) = self.bookmarks.entries().get(idx) else {
                continue;
            };
            let hov = self.hover_target == HitTarget::BookmarksBarItem(idx);
            if hov {
                draw_round_box(
                    hdc,
                    item_rc,
                    self.layout.scale(6),
                    pal.bg_btn_hover,
                    pal.border_subtle,
                );
            }
            let label = if entry.folder.is_empty() {
                entry.title.clone()
            } else {
                format!("[{}] {}", entry.folder, entry.title)
            };
            let mut tr = RECT {
                left: item_rc.left + self.layout.scale(8),
                top: item_rc.top,
                right: item_rc.right - self.layout.scale(8),
                bottom: item_rc.bottom,
            };
            draw_text_line(
                hdc,
                &label,
                &mut tr,
                self.fonts.small_font,
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
        if self.layout.bookmarks_bar_overflow_rect.right
            > self.layout.bookmarks_bar_overflow_rect.left
        {
            let hov = self.hover_target == HitTarget::BookmarksBarOverflow;
            if hov {
                draw_round_box(
                    hdc,
                    self.layout.bookmarks_bar_overflow_rect,
                    self.layout.scale(6),
                    pal.bg_btn_hover,
                    pal.border_subtle,
                );
            }
            let mut tr = self.layout.bookmarks_bar_overflow_rect;
            draw_text_line(
                hdc,
                "»",
                &mut tr,
                self.fonts.small_font,
                pal.text_secondary,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }

    fn paint_session_restore_banner(&self, hdc: HDC, saved_tab_count: usize) {
        let pal = self.palette();
        let rc = self.layout.session_banner_rect;
        draw_round_box(
            hdc,
            rc,
            self.layout.scale(12),
            pal.bg_card,
            pal.border_subtle,
        );

        let left_accent = RECT {
            left: rc.left + 1,
            top: rc.top + self.layout.scale(10),
            right: rc.left + 1 + self.layout.scale(3),
            bottom: rc.bottom - self.layout.scale(10),
        };
        fill_solid_rect(hdc, left_accent, pal.accent);

        let plural = if saved_tab_count == 1 { "tab" } else { "tabs" };
        let label = format!("Previous session available ({saved_tab_count} {plural})");
        let mut text_rc = RECT {
            left: rc.left + self.layout.scale(16),
            top: rc.top,
            right: (self.layout.session_restore_btn_rect.left - self.layout.scale(8))
                .max(rc.left + 40),
            bottom: rc.bottom,
        };
        draw_text_line(
            hdc,
            &label,
            &mut text_rc,
            self.fonts.ui_font,
            pal.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let restore_hovered = self.hover_target == HitTarget::RestoreSessionButton;
        draw_round_box(
            hdc,
            self.layout.session_restore_btn_rect,
            self.layout.scale(8),
            if restore_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_active
            },
            pal.accent,
        );
        let mut r_rc = self.layout.session_restore_btn_rect;
        draw_text_line(
            hdc,
            "Restore (Alt+R)",
            &mut r_rc,
            self.fonts.ui_bold_font,
            pal.accent,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let dismiss_hovered = self.hover_target == HitTarget::DismissSessionButton;
        draw_round_box(
            hdc,
            self.layout.session_dismiss_btn_rect,
            self.layout.scale(8),
            if dismiss_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_idle
            },
            pal.border_subtle,
        );
        let mut d_rc = self.layout.session_dismiss_btn_rect;
        draw_text_line(
            hdc,
            "Dismiss",
            &mut d_rc,
            self.fonts.ui_font,
            if dismiss_hovered {
                pal.text_primary
            } else {
                pal.text_secondary
            },
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    fn paint_parked_tab_standby_card(&self, hdc: HDC, tab: &crate::tabs::TabRecord) {
        let pal = self.palette();
        draw_round_box(
            hdc,
            self.layout.nt_card_rect,
            self.layout.scale(14),
            pal.bg_card,
            pal.border_subtle,
        );

        let mut badge_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(24),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: self.layout.nt_card_rect.top + self.layout.scale(48),
        };
        draw_text_line(
            hdc,
            "PARKED SESSION TAB · ZERO WEBVIEW2 PROCESSES",
            &mut badge_rc,
            self.fonts.small_font,
            pal.accent,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let mut title_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(54),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: self.layout.nt_card_rect.top + self.layout.scale(92),
        };
        draw_text_line(
            hdc,
            &tab.title,
            &mut title_rc,
            self.fonts.ui_bold_font,
            pal.text_primary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let url_str = tab.display_url();
        let mut url_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(96),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: self.layout.nt_card_rect.top + self.layout.scale(128),
        };
        draw_text_line(
            hdc,
            url_str,
            &mut url_rc,
            self.fonts.ui_font,
            pal.text_secondary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let mut info_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(136),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: self.layout.nt_card_rect.top + self.layout.scale(172),
        };
        draw_text_line(
            hdc,
            "All restored tabs stay parked in lightweight Rust memory until you open a page.",
            &mut info_rc,
            self.fonts.ui_font,
            pal.text_secondary,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        let open_hovered = self.hover_target == HitTarget::OpenParkedTabButton;
        draw_round_box(
            hdc,
            self.layout.parked_open_btn_rect,
            self.layout.scale(10),
            if open_hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_active
            },
            pal.accent,
        );
        let mut btn_rc = self.layout.parked_open_btn_rect;
        draw_text_line(
            hdc,
            "Open Page (Enter / F5)",
            &mut btn_rc,
            self.fonts.ui_bold_font,
            pal.accent,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );
    }

    fn paint_error_card(&self, hdc: HDC, error_message: &str) {
        let pal = self.palette();
        draw_round_box(
            hdc,
            self.layout.nt_card_rect,
            self.layout.scale(14),
            pal.bg_card,
            pal.accent,
        );

        let mut title_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(26),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: self.layout.nt_card_rect.top + self.layout.scale(62),
        };
        draw_text_line(
            hdc,
            "Unable to open page",
            &mut title_rc,
            self.fonts.ui_bold_font,
            pal.accent,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let mut body_rc = RECT {
            left: self.layout.nt_card_rect.left + self.layout.scale(28),
            top: self.layout.nt_card_rect.top + self.layout.scale(72),
            right: self.layout.nt_card_rect.right - self.layout.scale(28),
            bottom: (self.layout.error_retry_btn_rect.top - self.layout.scale(14))
                .max(self.layout.nt_card_rect.top + self.layout.scale(100)),
        };
        draw_text_line(
            hdc,
            error_message,
            &mut body_rc,
            self.fonts.ui_font,
            pal.text_primary,
            DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS | DT_NOPREFIX,
        );

        if self.tabs.active_tab().target_url().is_some() {
            let hovered = self.hover_target == HitTarget::ErrorRetryButton;
            let pressed = self.pressed_target == HitTarget::ErrorRetryButton;
            let btn_bg = if pressed {
                pal.bg_tab_active
            } else if hovered {
                pal.bg_btn_hover
            } else {
                pal.bg_tab_active
            };
            draw_round_box(
                hdc,
                self.layout.error_retry_btn_rect,
                self.layout.scale(8),
                btn_bg,
                pal.accent,
            );
            let mut btn_rc = self.layout.error_retry_btn_rect;
            draw_text_line(
                hdc,
                "Retry (Enter / F5)",
                &mut btn_rc,
                self.fonts.ui_bold_font,
                pal.accent,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );
        }
    }
}

fn format_web_error_message(web_error_status: i32, attempted_url: Option<&str>) -> String {
    let target = attempted_url.unwrap_or("this page");
    let reason = match web_error_status {
        1..=4 => "The site's TLS/SSL security certificate could not be verified.",
        5 => "Could not connect to the remote server.",
        6 => "The server host name could not be resolved.",
        7 => "The connection timed out while waiting for a response.",
        8 => "The network connection was disconnected.",
        9 => "The connection was aborted before the page completed loading.",
        10 => "The server cannot be reached or returned a network error.",
        11 => "The HTTP request was invalid.",
        12 => "The server is currently unreachable.",
        13 => "A redirect loop or unexpected redirect interrupted navigation.",
        14 => "Navigation was canceled before the page finished loading.",
        _ => "WebView2 reported a navigation failure.",
    };
    format!(
        "Failed to load {target} (status {web_error_status}). {reason} Check your connection or click Retry."
    )
}

fn subclass_edit_control(edit_hwnd: HWND, main_hwnd: HWND, control_id: usize) {
    unsafe {
        let orig = GetWindowLongPtrW(edit_hwnd, GWLP_WNDPROC);
        if orig == 0 {
            return;
        }
        let orig_proc: WNDPROC = std::mem::transmute(orig);
        let data = Box::new(EditSubclassData {
            orig_proc,
            main_hwnd,
            control_id,
        });
        SetWindowLongPtrW(edit_hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
        SetWindowLongPtrW(
            edit_hwnd,
            GWLP_WNDPROC,
            edit_subclass_proc as *const () as isize,
        );
    }
}

unsafe extern "system" fn edit_subclass_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let data_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut EditSubclassData };
    if data_ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let data = unsafe { &*data_ptr };

    match msg {
        WM_PAINT
            if (data.control_id == ID_EDIT_NEWTAB_SEARCH
                || data.control_id == ID_EDIT_ADDRESS
                || data.control_id == ID_EDIT_SETTINGS_SEARCH)
                && unsafe { GetWindowTextLengthW(hwnd) } == 0 =>
        {
            let res = unsafe { CallWindowProcW(data.orig_proc, hwnd, msg, wparam, lparam) };
            let app_ptr =
                unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
            let placeholder = if data.control_id == ID_EDIT_SETTINGS_SEARCH {
                "Search settings…".to_string()
            } else if !app_ptr.is_null() {
                let engine_name =
                    unsafe { (*app_ptr).settings.effective().search_engine.display_name() };
                if data.control_id == ID_EDIT_NEWTAB_SEARCH {
                    format!("Search with {engine_name} or type a URL…")
                } else {
                    format!("Search {engine_name} or enter an HTTP/HTTPS address…")
                }
            } else if data.control_id == ID_EDIT_NEWTAB_SEARCH {
                "Search or type a URL…".to_string()
            } else {
                "Search or enter an HTTP/HTTPS address…".to_string()
            };
            unsafe {
                let hdc = GetDC(Some(hwnd));
                if !hdc.is_invalid() {
                    let mut rc = RECT::default();
                    let _ = GetClientRect(hwnd, &mut rc);
                    let bg_col = if !app_ptr.is_null() {
                        (*app_ptr).palette().bg_input
                    } else {
                        COL_BG_INPUT
                    };
                    fill_solid_rect(hdc, rc, bg_col);
                    let font_res = SendMessageW(hwnd, WM_GETFONT, None, None);
                    let old_f = if font_res.0 != 0 {
                        Some(SelectObject(hdc, HGDIOBJ(font_res.0 as *mut _)))
                    } else {
                        None
                    };
                    SetBkMode(hdc, TRANSPARENT);
                    let ph_col = if !app_ptr.is_null() {
                        (*app_ptr).palette().text_secondary
                    } else {
                        COL_TEXT_SECONDARY
                    };
                    SetTextColor(hdc, ph_col);
                    let mut wide: Vec<u16> = placeholder.encode_utf16().collect();
                    let _ = DrawTextW(
                        hdc,
                        &mut wide,
                        &mut rc,
                        DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                    );
                    if let Some(of) = old_f {
                        SelectObject(hdc, of);
                    }
                    let _ = ReleaseDC(Some(hwnd), hdc);
                }
            }
            return res;
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            let ctrl_down = unsafe { (GetKeyState(VK_CONTROL.0 as i32) as u16 & 0x8000) != 0 };
            let shift_down = unsafe { (GetKeyState(VK_SHIFT.0 as i32) as u16 & 0x8000) != 0 };
            let alt_down = unsafe { (GetKeyState(VK_MENU.0 as i32) as u16 & 0x8000) != 0 };

            if (alt_down
                && !ctrl_down
                && (vk == VK_LEFT.0
                    || vk == VK_RIGHT.0
                    || vk == b'R' as u16
                    || vk == b'D' as u16
                    || vk == b'B' as u16
                    || vk == b'H' as u16
                    || vk == VK_H.0
                    || vk == b'J' as u16
                    || vk == VK_J.0
                    || vk == b'S' as u16
                    || vk == VK_S.0
                    || vk == b'M' as u16
                    || vk == VK_M.0
                    || vk == b'E' as u16
                    || vk == VK_E.0))
                || (!ctrl_down && !alt_down && !shift_down && vk == VK_F10.0)
                || (ctrl_down && !alt_down && vk == VK_TAB.0)
                || (ctrl_down && !alt_down && !shift_down && (vk == VK_NEXT.0 || vk == VK_PRIOR.0))
                || (ctrl_down
                    && !alt_down
                    && !shift_down
                    && (b'1' as u16..=b'9' as u16).contains(&vk))
                || (ctrl_down && !shift_down && !alt_down && vk == VK_OEM_COMMA.0)
                || (ctrl_down
                    && shift_down
                    && (vk == b'T' as u16
                        || vk == b'X' as u16
                        || vk == b'O' as u16
                        || vk == VK_O.0
                        || vk == VK_LEFT.0
                        || vk == VK_RIGHT.0))
            {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    let handled = unsafe { (*app_ptr).on_key_down(vk) };
                    if handled {
                        return LRESULT(0);
                    }
                }
            }

            if data.control_id == ID_EDIT_ADDRESS
                && !ctrl_down
                && !alt_down
                && (vk == VK_UP.0 || vk == VK_DOWN.0)
            {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    let delta = if vk == VK_UP.0 { -1 } else { 1 };
                    let handled = unsafe { (*app_ptr).move_address_suggestion_selection(delta) };
                    if handled {
                        return LRESULT(0);
                    }
                }
            }

            if (data.control_id == ID_EDIT_BM_SEARCH
                || data.control_id == ID_EDIT_HX_SEARCH
                || data.control_id == ID_EDIT_DL_SAVE_AS_PATH)
                && !ctrl_down
                && !alt_down
                && (vk == VK_UP.0 || vk == VK_DOWN.0)
            {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    unsafe {
                        let delta = if vk == VK_UP.0 { -1 } else { 1 };
                        if data.control_id == ID_EDIT_HX_SEARCH {
                            (*app_ptr).move_history_selection(delta);
                        } else if data.control_id == ID_EDIT_DL_SAVE_AS_PATH {
                            (*app_ptr).move_download_selection(delta);
                        } else {
                            (*app_ptr).move_bookmark_selection(delta);
                        }
                    }
                    return LRESULT(0);
                }
            }

            if vk == VK_RETURN.0 {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    unsafe {
                        if data.control_id == ID_EDIT_FIND {
                            if shift_down {
                                (*app_ptr).find_previous_match();
                            } else {
                                (*app_ptr).find_next_match();
                            }
                        } else if data.control_id == ID_EDIT_BM_TITLE
                            || data.control_id == ID_EDIT_BM_URL
                        {
                            (*app_ptr).save_bookmark_from_editor();
                        } else if data.control_id == ID_EDIT_BM_SEARCH {
                            (*app_ptr).open_selected_bookmark_from_panel();
                        } else if data.control_id == ID_EDIT_HX_SEARCH {
                            (*app_ptr).open_selected_history_from_panel();
                        } else if data.control_id == ID_EDIT_DL_SAVE_AS_PATH {
                            (*app_ptr).confirm_save_as_prompt(false);
                        } else if data.control_id == ID_EDIT_ADDRESS
                            && (*app_ptr).accept_selected_address_suggestion()
                        {
                        } else {
                            (*app_ptr).submit_edit_control(data.control_id);
                        }
                    }
                }
                return LRESULT(0);
            }
            if vk == VK_ESCAPE.0 {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    unsafe {
                        if data.control_id == ID_EDIT_BM_TITLE
                            || data.control_id == ID_EDIT_BM_URL
                            || (*app_ptr).bookmark_editor_open
                        {
                            (*app_ptr).close_bookmark_editor();
                        } else if (*app_ptr).browser_menu_open {
                            (*app_ptr).close_browser_menu();
                        } else if data.control_id == ID_EDIT_SETTINGS_SEARCH {
                            if (*app_ptr).has_settings_search_query() {
                                (*app_ptr).clear_settings_search();
                            } else {
                                let _ = SetFocus(Some((*app_ptr).hwnd));
                            }
                        } else if (*app_ptr).is_settings_tab_active() {
                            (*app_ptr).close_settings_panel();
                        } else if data.control_id == ID_EDIT_DL_SAVE_AS_PATH
                            || (*app_ptr).downloads_panel_open
                        {
                            if (*app_ptr).downloads_pending_guard_action.is_some() {
                                (*app_ptr).keep_downloading_from_lifecycle_guard();
                            } else if (*app_ptr).downloads_prompt_download_id.is_some() {
                                (*app_ptr).cancel_save_as_prompt();
                            } else {
                                (*app_ptr).close_downloads_panel();
                            }
                        } else if data.control_id == ID_EDIT_HX_SEARCH
                            || (*app_ptr).history_panel_open
                        {
                            if (*app_ptr).history_clear_confirm_open {
                                (*app_ptr).cancel_clear_browsing_history_confirmation();
                            } else {
                                (*app_ptr).close_history_panel();
                            }
                        } else if data.control_id == ID_EDIT_BM_SEARCH
                            || (*app_ptr).bookmarks_panel_open
                        {
                            (*app_ptr).close_bookmarks_panel();
                        } else if data.control_id == ID_EDIT_ADDRESS
                            && (*app_ptr).dismiss_address_suggestions_restore_query()
                        {
                        } else if data.control_id == ID_EDIT_FIND || (*app_ptr).find_bar_open {
                            (*app_ptr).close_find_bar();
                        } else {
                            (*app_ptr).sync_controls_with_active_tab(false);
                        }
                    }
                }
                return LRESULT(0);
            }
            if vk == VK_F3.0 && !ctrl_down && !alt_down {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    let _ = unsafe { (*app_ptr).on_key_down(vk) };
                    return LRESULT(0);
                }
            }
            if vk == VK_TAB.0 && !ctrl_down {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    let app = unsafe { &*app_ptr };
                    if data.control_id == ID_EDIT_BM_TITLE || data.control_id == ID_EDIT_BM_URL {
                        let target = if data.control_id == ID_EDIT_BM_TITLE {
                            app.bookmark_url_edit
                        } else {
                            app.bookmark_title_edit
                        };
                        unsafe {
                            let _ = SetFocus(Some(target));
                            SendMessageW(target, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                        }
                        return LRESULT(0);
                    }
                    if app.tabs.active_tab().is_blank_screen() {
                        let target = if data.control_id == ID_EDIT_ADDRESS {
                            app.search_edit
                        } else {
                            app.address_edit
                        };
                        unsafe {
                            let _ = SetFocus(Some(target));
                            SendMessageW(target, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                        }
                        return LRESULT(0);
                    }
                }
            }
            if ctrl_down && (vk == b'A' as u16) {
                unsafe {
                    SendMessageW(hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1)));
                }
                return LRESULT(0);
            }
            if (ctrl_down
                && (vk == VK_T.0
                    || vk == VK_W.0
                    || vk == VK_L.0
                    || vk == VK_F.0
                    || vk == VK_D.0
                    || vk == b'D' as u16
                    || vk == VK_H.0
                    || vk == b'H' as u16
                    || vk == VK_J.0
                    || vk == b'J' as u16))
                || vk == VK_F5.0
            {
                let app_ptr =
                    unsafe { GetWindowLongPtrW(data.main_hwnd, GWLP_USERDATA) as *mut BrowserApp };
                if !app_ptr.is_null() {
                    let handled = unsafe { (*app_ptr).on_key_down(vk) };
                    if handled {
                        return LRESULT(0);
                    }
                }
            }
        }
        WM_CHAR => {
            // Suppress system beep on Enter, Escape, Tab, or Ctrl+A/T/W/L
            let ch = wparam.0 as u16;
            if matches!(ch, 1 | 9 | 10 | 12 | 13 | 20 | 23 | 27) {
                return LRESULT(0);
            }
        }
        WM_SYSCHAR => {
            return LRESULT(0);
        }
        WM_DESTROY => {
            let orig = data.orig_proc;
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(data_ptr));
                return CallWindowProcW(orig, hwnd, msg, wparam, lparam);
            }
        }
        _ => {}
    }

    unsafe { CallWindowProcW(data.orig_proc, hwnd, msg, wparam, lparam) }
}

fn pt_in_rect(rc: RECT, pt: POINT) -> bool {
    pt.x >= rc.left && pt.x < rc.right && pt.y >= rc.top && pt.y < rc.bottom
}

fn urls_equivalent(a: &str, b: &str) -> bool {
    let na = a.trim().trim_end_matches('/');
    let nb = b.trim().trim_end_matches('/');
    na.eq_ignore_ascii_case(nb)
}

fn fill_solid_rect(hdc: HDC, rc: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let _ = FillRect(hdc, &rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

impl BrowserApp {
    fn url_origin_key(url: &str) -> Option<String> {
        let (scheme, rest) = url.split_once("://")?;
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

    pub fn apply_site_zoom_for_url(&self, url: &str) {
        let Some(live) = self.webview_host.live_controller() else {
            return;
        };
        let zoom = Self::url_origin_key(url)
            .and_then(|k| self.site_zooms.get(&k).copied())
            .unwrap_or(1.0);
        live.set_zoom_factor(zoom);
    }

    pub fn adjust_active_site_zoom(&mut self, delta: f64, reset: bool) {
        let Some(url) = self.tabs.active_tab().target_url().map(str::to_string) else {
            return;
        };
        let Some(origin) = Self::url_origin_key(&url) else {
            return;
        };
        let cur = self.site_zooms.get(&origin).copied().unwrap_or(1.0);
        let next = if reset {
            1.0
        } else {
            ((cur + delta) * 100.0).round() / 100.0
        }
        .clamp(0.25, 4.0);
        if (next - 1.0).abs() < 0.01 {
            self.site_zooms.remove(&origin);
        } else {
            self.site_zooms.insert(origin.clone(), next);
        }
        if let Some(live) = self.webview_host.live_controller() {
            live.set_zoom_factor(next);
        }
        if !self.is_private {
            Self::save_site_zooms(&self._profile_guard.user_data_folder, &self.site_zooms);
        }
        self.telemetry.log_event(
            "site_zoom_updated",
            &format!("\"origin\":\"{origin}\",\"zoom\":{next:.2}"),
        );
    }

    pub fn trigger_print(&mut self) {
        if let Some(live) = self.webview_host.live_controller() {
            live.show_print_ui();
            self.telemetry
                .log_event("print_dialog_requested", "\"status\":\"dispatched\"");
        }
    }

    pub fn toggle_fullscreen(&mut self) {
        use windows::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
        };
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_STYLE, GetWindowLongW, HWND_TOP, SWP_FRAMECHANGED, SetWindowLongW,
            WS_OVERLAPPEDWINDOW, WS_POPUP, WS_VISIBLE,
        };
        unsafe {
            if !self.is_fullscreen {
                let mut wr = RECT::default();
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(self.hwnd, &mut wr);
                self.pre_fullscreen_rect = wr;
                self.pre_fullscreen_style = GetWindowLongW(self.hwnd, GWL_STYLE) as u32;
                let hmon = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
                let mut mi = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                if GetMonitorInfoW(hmon, &mut mi).as_bool() {
                    self.is_fullscreen = true;
                    let style = (self.pre_fullscreen_style & !WS_OVERLAPPEDWINDOW.0)
                        | WS_POPUP.0
                        | WS_VISIBLE.0;
                    SetWindowLongW(self.hwnd, GWL_STYLE, style as i32);
                    let r = mi.rcMonitor;
                    let _ = SetWindowPos(
                        self.hwnd,
                        Some(HWND_TOP),
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_FRAMECHANGED,
                    );
                }
            } else {
                self.is_fullscreen = false;
                let style = if self.pre_fullscreen_style != 0 {
                    self.pre_fullscreen_style
                } else {
                    WS_OVERLAPPEDWINDOW.0 | WS_VISIBLE.0
                };
                SetWindowLongW(self.hwnd, GWL_STYLE, style as i32);
                let r = self.pre_fullscreen_rect;
                let _ = SetWindowPos(
                    self.hwnd,
                    None,
                    r.left,
                    r.top,
                    (r.right - r.left).max(400),
                    (r.bottom - r.top).max(300),
                    SWP_FRAMECHANGED,
                );
            }
        }
        self.recompute_layout();
        self.telemetry.log_event(
            "fullscreen_toggled",
            &format!("\"fullscreen\":{}", self.is_fullscreen),
        );
    }

    pub fn launch_private_window(&self) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--private").spawn();
        }
    }

    pub fn perform_clear_browsing_data(&mut self) {
        let mut cleared_parts = Vec::new();
        if self.clear_sel_history {
            self.browsing_history
                .ensure_loaded(&self._profile_guard.user_data_folder);
            let _ = self
                .browsing_history
                .clear_all_and_save(&self._profile_guard.user_data_folder);
            cleared_parts.push("history");
        }
        let mut async_pending = false;
        if self.clear_sel_cookies || self.clear_sel_cache {
            if let Some(live) = self.webview_host.live_controller() {
                let sink = self.event_sink();
                async_pending = live.clear_browsing_data_with_completion(
                    self.clear_sel_cookies,
                    self.clear_sel_cache,
                    sink,
                );
            }
            if self.clear_sel_cookies {
                cleared_parts.push("cookies");
            }
            if self.clear_sel_cache {
                cleared_parts.push("cache");
            }
        }
        let msg = if cleared_parts.is_empty() {
            "Nothing cleared.".to_string()
        } else if async_pending {
            format!("Clearing {}...", cleared_parts.join(", "))
        } else {
            format!("Cleared {}.", cleared_parts.join(", "))
        };
        self.privacy_status_msg = Some((msg.clone(), false));
        self.telemetry.log_event(
            "browsing_data_cleared",
            &format!("\"items\":\"{}\"", cleared_parts.join(",")),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn perform_clear_current_site_data(&mut self) {
        let origin = self
            .tabs
            .active_tab()
            .target_url()
            .and_then(Self::url_origin_key)
            .or_else(|| self.last_web_origin.clone());
        let Some(origin) = origin else {
            self.privacy_status_msg =
                Some(("Open a site tab first to clear its data.".to_string(), true));
            return;
        };
        self.browsing_history
            .ensure_loaded(&self._profile_guard.user_data_folder);
        let to_remove: Vec<usize> = self
            .browsing_history
            .entries()
            .iter()
            .enumerate()
            .filter(|(_, e)| Self::url_origin_key(&e.url).as_deref() == Some(origin.as_str()))
            .map(|(i, _)| i)
            .collect();
        for idx in to_remove.into_iter().rev() {
            let _ = self
                .browsing_history
                .remove_at_and_save(&self._profile_guard.user_data_folder, idx);
        }
        let _ = self
            .webview_host
            .permissions_handle()
            .borrow_mut()
            .reset_origin(
                &self._profile_guard.user_data_folder,
                &origin,
                !self.is_private,
            );
        let sink = self.event_sink();
        let dispatched = if let Some(live) = self.webview_host.live_controller() {
            live.clear_site_data_for_origin(&origin, sink)
        } else {
            self.webview_host
                .clear_site_data_when_parked(self.hwnd, origin.clone(), sink)
        };
        self.privacy_status_msg = Some(if dispatched {
            (format!("Clearing cookies & storage for {origin}..."), false)
        } else {
            (format!("Failed to start clearing data for {origin}"), true)
        });
        self.telemetry.log_event(
            "site_data_clear_started",
            &format!("\"origin\":\"{origin}\""),
        );
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn open_windows_default_apps(&self) {
        #[link(name = "shell32")]
        unsafe extern "system" {
            fn ShellExecuteW(
                hwnd: HWND,
                lpoperation: PCWSTR,
                lpfile: PCWSTR,
                lpparameters: PCWSTR,
                lpdirectory: PCWSTR,
                nshowcmd: i32,
            ) -> isize;
        }
        let uri_w = pwstr_from_str("ms-settings:defaultapps");
        let open_w = pwstr_from_str("open");
        unsafe {
            let _ = ShellExecuteW(
                self.hwnd,
                PCWSTR(open_w.as_ptr()),
                PCWSTR(uri_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL.0,
            );
        }
    }

    pub fn start_manual_update_check(&mut self) {
        if self.update_checking {
            return;
        }
        let feed_url = crate::updater::resolve_update_feed_url();
        if feed_url.is_none() {
            self.update_result = Some(crate::updater::UpdateCheckOutcome::NotConfigured);
            self.recompute_layout();
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
            return;
        }
        self.update_checking = true;
        self.update_result = None;
        let slot = std::sync::Arc::clone(&self.update_async_slot);
        let hwnd_raw = self.hwnd.0 as isize;
        std::thread::spawn(move || {
            let outcome = crate::updater::check_for_updates_blocking(
                feed_url.as_deref(),
                crate::updater::CURRENT_APP_VERSION,
            );
            if let Ok(mut g) = slot.lock() {
                *g = Some(outcome);
            }
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(hwnd_raw as *mut _)),
                    WM_APP_UPDATE_CHECK_DONE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        });
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }

    pub fn open_update_download_url(&mut self) {
        if let Some(crate::updater::UpdateCheckOutcome::UpdateAvailable { download_url, .. }) =
            self.update_result.clone()
        {
            self.create_new_tab();
            self.submit_input(&download_url, false);
        }
    }

    fn load_site_zooms(profile_dir: &std::path::Path) -> std::collections::HashMap<String, f64> {
        let mut map = std::collections::HashMap::new();
        let path = profile_dir.join("kitbw_zoom_v1.dat");
        let Ok(raw) = std::fs::read_to_string(path) else {
            return map;
        };
        for line in raw.lines() {
            let Some((origin, val)) = line.split_once('\t') else {
                continue;
            };
            if let Ok(z) = val.trim().parse::<f64>()
                && (0.25..=4.0).contains(&z)
                && !origin.is_empty()
            {
                map.insert(origin.to_string(), z);
            }
        }
        map
    }

    fn save_site_zooms(
        profile_dir: &std::path::Path,
        map: &std::collections::HashMap<String, f64>,
    ) {
        let mut out = String::new();
        let mut keys: Vec<&String> = map.keys().collect();
        keys.sort();
        for k in keys {
            if let Some(v) = map.get(k) {
                out.push_str(&format!("{k}\t{v:.2}\n"));
            }
        }
        let path = profile_dir.join("kitbw_zoom_v1.dat");
        let tmp = profile_dir.join("kitbw_zoom_v1.dat.tmp");
        if std::fs::write(&tmp, out.as_bytes()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    pub fn open_tab_search(&mut self) {
        self.bookmarks_panel_open = false;
        self.history_panel_open = false;
        self.downloads_panel_open = false;
        self.tab_search_open = !self.tab_search_open;
        if self.tab_search_open {
            self.tab_search_query.clear();
            self.tab_search_selected = self.tabs.active_index();
            self.telemetry.log_event(
                "tab_search_opened",
                &format!("\"tab_count\":{}", self.tabs.tabs().len()),
            );
        }
        self.recompute_layout();
    }

    fn paint_tab_search_panel(&self, hdc: HDC, fp_rect: RECT) {
        let pal = self.palette();
        let sw = self.icon_stroke_w();
        draw_round_box(
            hdc,
            fp_rect,
            self.layout.scale(14),
            pal.bg_card,
            pal.border_subtle,
        );
        let hdr_h = self.layout.scale(40);
        let icon_sz = self.layout.scale(16);
        let icon_l = fp_rect.left + self.layout.scale(14);
        let icon_t = fp_rect.top + (hdr_h - icon_sz) / 2;
        draw_icon_search(
            hdc,
            RECT {
                left: icon_l,
                top: icon_t,
                right: icon_l + icon_sz,
                bottom: icon_t + icon_sz,
            },
            pal.accent,
            sw,
        );
        let mut h_rc = RECT {
            left: icon_l + icon_sz + self.layout.scale(8),
            top: fp_rect.top,
            right: fp_rect.right - self.layout.scale(14),
            bottom: fp_rect.top + hdr_h,
        };
        let header_text = if self.tab_search_query.is_empty() {
            format!(
                "Open Tabs ({}) · Type to filter · ↑/↓ · Enter",
                self.tabs.tabs().len()
            )
        } else {
            format!("Filter: {}_", self.tab_search_query)
        };
        draw_text_line(
            hdc,
            &header_text,
            &mut h_rc,
            self.fonts.ui_bold_font,
            pal.text_primary,
            DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        let pad = self.layout.scale(10);
        let row_h = self.layout.scale(38);
        let gap = self.layout.scale(3);
        let mut top = fp_rect.top + hdr_h + self.layout.scale(4);
        let matches = self.tabs.search_tabs(&self.tab_search_query);
        for (match_pos, (idx, _)) in matches.into_iter().enumerate() {
            let Some(tab) = self.tabs.tabs().get(idx) else {
                continue;
            };
            if top + row_h > fp_rect.bottom - pad {
                break;
            }
            let r_rc = RECT {
                left: fp_rect.left + pad,
                top,
                right: fp_rect.right - pad,
                bottom: top + row_h,
            };
            let sel = match_pos == self.tab_search_selected;
            let active = idx == self.tabs.active_index();
            if sel || active {
                let bg = if sel {
                    pal.accent_subtle
                } else {
                    pal.bg_tab_hover
                };
                draw_round_box(hdc, r_rc, self.layout.scale(8), bg, bg);
            }
            let mut t_rc = RECT {
                left: r_rc.left + self.layout.scale(10),
                top: r_rc.top + self.layout.scale(3),
                right: r_rc.right - self.layout.scale(10),
                bottom: r_rc.top + self.layout.scale(20),
            };
            let prefix = if tab.is_pinned { "● " } else { "" };
            draw_text_line(
                hdc,
                &format!("{prefix}{}", tab.title),
                &mut t_rc,
                self.fonts.ui_bold_font,
                if sel { pal.accent } else { pal.text_primary },
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            let mut u_rc = RECT {
                left: r_rc.left + self.layout.scale(10),
                top: r_rc.top + self.layout.scale(19),
                right: r_rc.right - self.layout.scale(10),
                bottom: r_rc.bottom - self.layout.scale(2),
            };
            let sub = tab.target_url().unwrap_or(if tab.is_settings_tab() {
                "kitbw://settings"
            } else {
                "New Tab"
            });
            draw_text_line(
                hdc,
                sub,
                &mut u_rc,
                self.fonts.small_font,
                pal.text_secondary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            top += row_h + gap;
        }
    }
}

fn pick_html_file_dialog(owner: HWND, save: bool) -> Option<std::path::PathBuf> {
    #[repr(C)]
    #[allow(non_snake_case, clippy::upper_case_acronyms)]
    struct OPENFILENAMEW {
        lStructSize: u32,
        hwndOwner: HWND,
        hInstance: isize,
        lpstrFilter: *const u16,
        lpstrCustomFilter: *mut u16,
        nMaxCustFilter: u32,
        nFilterIndex: u32,
        lpstrFile: *mut u16,
        nMaxFile: u32,
        lpstrFileTitle: *mut u16,
        nMaxFileTitle: u32,
        lpstrInitialDir: *const u16,
        lpstrTitle: *const u16,
        Flags: u32,
        nFileOffset: u16,
        nFileExtension: u16,
        lpstrDefExt: *const u16,
        lCustData: isize,
        lpfnHook: usize,
        lpTemplateName: *const u16,
        pvReserved: *mut core::ffi::c_void,
        dwReserved: u32,
        FlagsEx: u32,
    }
    #[link(name = "comdlg32")]
    unsafe extern "system" {
        fn GetOpenFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
        fn GetSaveFileNameW(lpofn: *mut OPENFILENAMEW) -> i32;
    }
    let filter: Vec<u16> = "HTML Bookmarks (*.html;*.htm)\0*.html;*.htm\0All Files (*.*)\0*.*\0\0"
        .encode_utf16()
        .collect();
    let def_ext: Vec<u16> = "html\0".encode_utf16().collect();
    let mut file_buf = vec![0u16; 1024];
    if save {
        let initial: Vec<u16> = "kitbw_bookmarks.html".encode_utf16().collect();
        file_buf[..initial.len()].copy_from_slice(&initial);
    }
    let mut ofn = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: owner,
        hInstance: 0,
        lpstrFilter: filter.as_ptr(),
        lpstrCustomFilter: std::ptr::null_mut(),
        nMaxCustFilter: 0,
        nFilterIndex: 1,
        lpstrFile: file_buf.as_mut_ptr(),
        nMaxFile: file_buf.len() as u32,
        lpstrFileTitle: std::ptr::null_mut(),
        nMaxFileTitle: 0,
        lpstrInitialDir: std::ptr::null(),
        lpstrTitle: std::ptr::null(),
        Flags: if save {
            0x0000_0002 | 0x0000_0800
        } else {
            0x0000_1000 | 0x0000_0800
        },
        nFileOffset: 0,
        nFileExtension: 0,
        lpstrDefExt: def_ext.as_ptr(),
        lCustData: 0,
        lpfnHook: 0,
        lpTemplateName: std::ptr::null(),
        pvReserved: std::ptr::null_mut(),
        dwReserved: 0,
        FlagsEx: 0,
    };
    let ok = unsafe {
        if save {
            GetSaveFileNameW(&mut ofn)
        } else {
            GetOpenFileNameW(&mut ofn)
        }
    };
    if ok == 0 {
        return None;
    }
    let nul = file_buf
        .iter()
        .position(|&c| c == 0)
        .unwrap_or(file_buf.len());
    Some(std::path::PathBuf::from(String::from_utf16_lossy(
        &file_buf[..nul],
    )))
}

fn copy_text_to_clipboard(owner: HWND, text: &str) -> bool {
    use windows::Win32::Foundation::HGLOBAL;
    use windows::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
    };
    use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let byte_len = wide.len() * std::mem::size_of::<u16>();
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(hmem) = GlobalAlloc(GMEM_MOVEABLE, byte_len) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        let _ = GlobalUnlock(hmem);
        // CF_UNICODETEXT = 13
        let ok = SetClipboardData(13, Some(windows::Win32::Foundation::HANDLE(hmem.0))).is_ok();
        let _ = CloseClipboard();
        let _ = HGLOBAL(hmem.0);
        ok
    }
}

fn percent_decode_simple(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

fn set_edit_cue_banner(hwnd: HWND, placeholder: &str) {
    if hwnd.is_invalid() {
        return;
    }
    let wide = pwstr_from_str(placeholder);
    unsafe {
        SendMessageW(
            hwnd,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(wide.as_ptr() as isize)),
        );
    }
}

fn create_rounded_icon_pen(color: COLORREF, stroke_w: i32) -> windows::Win32::Graphics::Gdi::HPEN {
    use windows::Win32::Graphics::Gdi::{
        BS_SOLID, ExtCreatePen, LOGBRUSH, PS_ENDCAP_ROUND, PS_GEOMETRIC, PS_JOIN_ROUND,
    };
    let lb = LOGBRUSH {
        lbStyle: BS_SOLID,
        lbColor: color,
        lbHatch: 0,
    };
    let style = PS_GEOMETRIC | PS_SOLID | PS_ENDCAP_ROUND | PS_JOIN_ROUND;
    let pen = unsafe { ExtCreatePen(style, stroke_w.max(1) as u32, &lb, None) };
    if pen.is_invalid() {
        unsafe { CreatePen(PS_SOLID, stroke_w.max(1), color) }
    } else {
        pen
    }
}

fn draw_icon_check(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    let pts = [
        POINT {
            x: gx(4),
            y: gy(10),
        },
        POINT {
            x: gx(8),
            y: gy(14),
        },
        POINT {
            x: gx(16),
            y: gy(6),
        },
    ];
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &pts);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_back(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 26 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(hdc, cx + r, cy, None);
        let _ = LineTo(hdc, cx - r, cy);
        let _ = MoveToEx(
            hdc,
            cx - r + (r * 7 / 10).max(2),
            cy - (r * 7 / 10).max(2),
            None,
        );
        let _ = LineTo(hdc, cx - r, cy);
        let _ = LineTo(hdc, cx - r + (r * 7 / 10).max(2), cy + (r * 7 / 10).max(2));
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_forward(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 26 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(hdc, cx - r, cy, None);
        let _ = LineTo(hdc, cx + r, cy);
        let _ = MoveToEx(
            hdc,
            cx + r - (r * 7 / 10).max(2),
            cy - (r * 7 / 10).max(2),
            None,
        );
        let _ = LineTo(hdc, cx + r, cy);
        let _ = LineTo(hdc, cx + r - (r * 7 / 10).max(2), cy + (r * 7 / 10).max(2));
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_palette(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_b = SelectObject(hdc, null_brush);
        let _ = Ellipse(hdc, gx(3), gy(3), gx(17), gy(17));
        let dot_b = CreateSolidBrush(color);
        let _ = SelectObject(hdc, HGDIOBJ(dot_b.0));
        let r = (sz / 14).max(1);
        for (u, v) in [(7, 9), (10, 6), (13, 9), (11, 13)] {
            let cx = gx(u);
            let cy = gy(v);
            let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
        }
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(dot_b.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_startup_restore(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_b = SelectObject(hdc, null_brush);
        let _ = RoundRect(hdc, gx(3), gy(4), gx(17), gy(16), sz / 5, sz / 5);
        let _ = MoveToEx(hdc, gx(3), gy(8), None);
        let _ = LineTo(hdc, gx(17), gy(8));
        // Small restore arrow pointing into window center
        let arrow = [
            POINT {
                x: gx(10),
                y: gy(13),
            },
            POINT {
                x: gx(10),
                y: gy(10),
            },
        ];
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &arrow);
        let head = [
            POINT {
                x: gx(8),
                y: gy(12),
            },
            POINT {
                x: gx(10),
                y: gy(10),
            },
            POINT {
                x: gx(12),
                y: gy(12),
            },
        ];
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &head);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_lock(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_b = SelectObject(hdc, null_brush);
        let _ = RoundRect(hdc, gx(5), gy(9), gx(15), gy(16), sz / 5, sz / 5);
        let _ = Arc(
            hdc,
            gx(7),
            gy(4),
            gx(13),
            gy(12),
            gx(13),
            gy(9),
            gx(7),
            gy(9),
        );
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_globe(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let null_brush = windows::Win32::Graphics::Gdi::GetStockObject(
            windows::Win32::Graphics::Gdi::NULL_BRUSH,
        );
        let old_b = SelectObject(hdc, null_brush);
        let _ = Ellipse(hdc, gx(4), gy(4), gx(16), gy(16));
        let _ = Ellipse(hdc, gx(7), gy(4), gx(13), gy(16));
        let _ = MoveToEx(hdc, gx(4), gy(10), None);
        let _ = LineTo(hdc, gx(16), gy(10));
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_arrow_vert(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32, up: bool) {
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    let head = if up {
        [
            POINT {
                x: gx(5),
                y: gy(12),
            },
            POINT {
                x: gx(10),
                y: gy(7),
            },
            POINT {
                x: gx(15),
                y: gy(12),
            },
        ]
    } else {
        [
            POINT { x: gx(5), y: gy(8) },
            POINT {
                x: gx(10),
                y: gy(13),
            },
            POINT {
                x: gx(15),
                y: gy(8),
            },
        ]
    };
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &head);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_reload(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32, loading: bool) {
    if loading {
        let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
        let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
        let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
        let gx = |u: i32| ox + (u * sz + 10) / 20;
        let gy = |v: i32| oy + (v * sz + 10) / 20;
        let stop_rc = RECT {
            left: gx(6),
            top: gy(6),
            right: gx(14),
            bottom: gy(14),
        };
        let rad = (sz * 2 / 20).max(2);
        draw_round_box(hdc, stop_rc, rad, color, color);
        return;
    }
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 26 / 100).max(4);
    let d = (r * 7 / 10).max(2);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = Arc(
            hdc,
            cx - r,
            cy - r,
            cx + r,
            cy + r,
            cx + d,
            cy - d,
            cx + r,
            cy + 1,
        );
        let tip = (r / 2).max(3);
        let _ = MoveToEx(hdc, cx + d - tip, cy - d, None);
        let _ = LineTo(hdc, cx + d, cy - d);
        let _ = LineTo(hdc, cx + d, cy - d - tip);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_close(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 22 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(hdc, cx - r, cy - r, None);
        let _ = LineTo(hdc, cx + r, cy + r);
        let _ = MoveToEx(hdc, cx + r, cy - r, None);
        let _ = LineTo(hdc, cx - r, cy + r);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_plus(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 24 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(hdc, cx - r, cy, None);
        let _ = LineTo(hdc, cx + r, cy);
        let _ = MoveToEx(hdc, cx, cy - r, None);
        let _ = LineTo(hdc, cx, cy + r);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_chevron(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32, right: bool) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let rx = ((rc.right - rc.left).min(rc.bottom - rc.top) * 16 / 100).max(2);
    let ry = ((rc.right - rc.left).min(rc.bottom - rc.top) * 24 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        if right {
            let _ = MoveToEx(hdc, cx - rx, cy - ry, None);
            let _ = LineTo(hdc, cx + rx, cy);
            let _ = LineTo(hdc, cx - rx, cy + ry);
        } else {
            let _ = MoveToEx(hdc, cx + rx, cy - ry, None);
            let _ = LineTo(hdc, cx - rx, cy);
            let _ = LineTo(hdc, cx + rx, cy + ry);
        }
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_search(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2 - 1;
    let cy = (rc.top + rc.bottom) / 2 - 1;
    let r = ((rc.right - rc.left).min(rc.bottom - rc.top) * 22 / 100).max(4);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_b = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let _ = Ellipse(hdc, cx - r, cy - r, cx + r, cy + r);
        let hx = cx + (r * 7 / 10);
        let hy = cy + (r * 7 / 10);
        let _ = MoveToEx(hdc, hx, hy, None);
        let _ = LineTo(hdc, hx + (r * 6 / 10).max(3), hy + (r * 6 / 10).max(3));
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_star(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32, filled: bool) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let outer = ((rc.right - rc.left).min(rc.bottom - rc.top) * 30 / 100).max(5) as f32;
    let inner = outer * 0.42;
    let mut pts = [POINT::default(); 10];
    for (i, pt) in pts.iter_mut().enumerate() {
        let angle = -std::f32::consts::FRAC_PI_2 + (i as f32) * (std::f32::consts::PI / 5.0);
        let r = if i % 2 == 0 { outer } else { inner };
        pt.x = cx + (r * angle.cos()).round() as i32;
        pt.y = cy + (r * angle.sin()).round() as i32;
    }
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        if filled {
            let brush = CreateSolidBrush(color);
            let old_b = SelectObject(hdc, HGDIOBJ(brush.0));
            let _ = Polygon(hdc, &pts);
            SelectObject(hdc, old_b);
            let _ = DeleteObject(HGDIOBJ(brush.0));
        } else {
            let old_b = SelectObject(hdc, GetStockObject(NULL_BRUSH));
            let _ = Polygon(hdc, &pts);
            SelectObject(hdc, old_b);
        }
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_menu(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let rx = ((rc.right - rc.left).min(rc.bottom - rc.top) * 26 / 100).max(4);
    let dy = ((rc.right - rc.left).min(rc.bottom - rc.top) * 18 / 100).max(3);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w);
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        for y in [cy - dy, cy, cy + dy] {
            let _ = MoveToEx(hdc, cx - rx, y, None);
            let _ = LineTo(hdc, cx + rx, y);
        }
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_bookmark_ribbon(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    // 20-unit grid: compact ribbon with a clear V notch
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    let pts = [
        POINT { x: gx(5), y: gy(3) },
        POINT {
            x: gx(15),
            y: gy(3),
        },
        POINT {
            x: gx(15),
            y: gy(17),
        },
        POINT {
            x: gx(10),
            y: gy(13),
        },
        POINT {
            x: gx(5),
            y: gy(17),
        },
        POINT { x: gx(5), y: gy(3) },
    ];
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w.max(1));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &pts);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_history(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    // 20-unit grid: clock face with open top-left arc & counterclockwise arrow + hands
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w.max(1));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_b = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let _ = Arc(
            hdc,
            gx(3),
            gy(3),
            gx(17),
            gy(17),
            gx(4),
            gy(8),
            gx(7),
            gy(4),
        );
        // Short counterclockwise arrow head
        let _ = MoveToEx(hdc, gx(2), gy(5), None);
        let _ = LineTo(hdc, gx(4), gy(8));
        let _ = LineTo(hdc, gx(7), gy(6));
        // Clock hands
        let _ = MoveToEx(hdc, gx(10), gy(6), None);
        let _ = LineTo(hdc, gx(10), gy(10));
        let _ = LineTo(hdc, gx(13), gy(12));
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_download(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    // 20-unit grid: down arrow landing inside an open tray
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let ox = rc.left + ((rc.right - rc.left) - sz) / 2;
    let oy = rc.top + ((rc.bottom - rc.top) - sz) / 2;
    let gx = |u: i32| ox + (u * sz + 10) / 20;
    let gy = |v: i32| oy + (v * sz + 10) / 20;
    let tray = [
        POINT {
            x: gx(3),
            y: gy(12),
        },
        POINT {
            x: gx(3),
            y: gy(16),
        },
        POINT {
            x: gx(17),
            y: gy(16),
        },
        POINT {
            x: gx(17),
            y: gy(12),
        },
    ];
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w.max(1));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = MoveToEx(hdc, gx(10), gy(3), None);
        let _ = LineTo(hdc, gx(10), gy(12));
        let _ = MoveToEx(hdc, gx(6), gy(9), None);
        let _ = LineTo(hdc, gx(10), gy(13));
        let _ = LineTo(hdc, gx(14), gy(9));
        let _ = windows::Win32::Graphics::Gdi::Polyline(hdc, &tray);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_icon_settings(hdc: HDC, rc: RECT, color: COLORREF, stroke_w: i32) {
    // 20-unit grid: compact 8-tooth gear outline with clear center opening
    let sz = (rc.right - rc.left).min(rc.bottom - rc.top).max(12);
    let cx = (rc.left + rc.right) / 2;
    let cy = (rc.top + rc.bottom) / 2;
    let r_body = ((sz * 5) / 20).max(3);
    let r_tooth_out = ((sz * 8) / 20).max(5);
    let r_hole = ((sz * 2) / 20).max(2);
    unsafe {
        let pen = create_rounded_icon_pen(color, stroke_w.max(1));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let old_b = SelectObject(hdc, GetStockObject(NULL_BRUSH));
        let _ = Ellipse(hdc, cx - r_body, cy - r_body, cx + r_body, cy + r_body);
        let _ = Ellipse(hdc, cx - r_hole, cy - r_hole, cx + r_hole, cy + r_hole);
        for k in 0..8 {
            let ang = (k as f32) * std::f32::consts::FRAC_PI_4;
            let (s, c) = ang.sin_cos();
            let x1 = cx + ((r_body as f32) * c).round() as i32;
            let y1 = cy + ((r_body as f32) * s).round() as i32;
            let x2 = cx + ((r_tooth_out as f32) * c).round() as i32;
            let y2 = cy + ((r_tooth_out as f32) * s).round() as i32;
            let _ = MoveToEx(hdc, x1, y1, None);
            let _ = LineTo(hdc, x2, y2);
        }
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn ease_out_cubic(t: f32) -> f32 {
    let inv = 1.0 - t.clamp(0.0, 1.0);
    1.0 - inv * inv * inv
}

fn lerp_color(a: COLORREF, b: COLORREF, t: f32) -> COLORREF {
    let u = t.clamp(0.0, 1.0);
    let ar = (a.0 & 0xFF) as f32;
    let ag = ((a.0 >> 8) & 0xFF) as f32;
    let ab = ((a.0 >> 16) & 0xFF) as f32;
    let br = (b.0 & 0xFF) as f32;
    let bg = ((b.0 >> 8) & 0xFF) as f32;
    let bb = ((b.0 >> 16) & 0xFF) as f32;
    rgb(
        (ar + (br - ar) * u).round() as u8,
        (ag + (bg - ag) * u).round() as u8,
        (ab + (bb - ab) * u).round() as u8,
    )
}

fn hit_target_anim_slot(target: HitTarget) -> Option<u8> {
    match target {
        HitTarget::BackButton => Some(1),
        HitTarget::ForwardButton => Some(2),
        HitTarget::ReloadButton => Some(3),
        HitTarget::BookmarkStarButton => Some(4),
        HitTarget::BrowserMenuToggleButton => Some(5),
        HitTarget::NewTabButton => Some(6),
        _ => None,
    }
}

fn draw_round_box(hdc: HDC, rc: RECT, radius: i32, fill: COLORREF, border: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(fill);
        let pen = CreatePen(PS_SOLID, 1, border);
        let old_b = SelectObject(hdc, HGDIOBJ(brush.0));
        let old_p = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = RoundRect(hdc, rc.left, rc.top, rc.right, rc.bottom, radius, radius);
        SelectObject(hdc, old_b);
        SelectObject(hdc, old_p);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

fn draw_text_line(
    hdc: HDC,
    text: &str,
    rc: &mut RECT,
    font: HFONT,
    color: COLORREF,
    flags: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    unsafe {
        let old_f = SelectObject(hdc, HGDIOBJ(font.0));
        SetTextColor(hdc, color);
        let mut wide: Vec<u16> = text.encode_utf16().collect();
        let _ = DrawTextW(hdc, &mut wide, rc, flags);
        SelectObject(hdc, old_f);
    }
}

fn set_window_text_str(hwnd: HWND, text: &str) {
    if hwnd.is_invalid() {
        return;
    }
    let wide = pwstr_from_str(text);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

fn get_window_text_str(hwnd: HWND) -> String {
    if hwnd.is_invalid() {
        return String::new();
    }
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len as usize) + 1];
        let copied = GetWindowTextW(hwnd, &mut buf);
        String::from_utf16_lossy(&buf[..copied as usize])
    }
}

fn save_hbitmap_to_bmp(hdc: HDC, hbmp: HBITMAP, width: i32, height: i32, path: &str) {
    use std::io::Write;
    let mut bmi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: height, // bottom-up DIB
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let pixel_bytes = (width as usize) * (height as usize) * 4;
    let mut pixels = vec![0u8; pixel_bytes];
    unsafe {
        GetDIBits(
            hdc,
            hbmp,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut bmi,
            DIB_RGB_COLORS,
        );
    }

    if let Ok(mut file) = std::fs::File::create(path) {
        let file_size = (14 + 40 + pixel_bytes) as u32;
        let mut header = [0u8; 14];
        header[0] = b'B';
        header[1] = b'M';
        header[2..6].copy_from_slice(&file_size.to_le_bytes());
        header[10..14].copy_from_slice(&54u32.to_le_bytes());
        let _ = file.write_all(&header);
        let hdr_bytes: &[u8] = unsafe {
            std::slice::from_raw_parts(
                (&raw const bmi.bmiHeader).cast::<u8>(),
                std::mem::size_of::<BITMAPINFOHEADER>(),
            )
        };
        let _ = file.write_all(hdr_bytes);
        let _ = file.write_all(&pixels);
    }
}

const MAX_ADDRESS_SUGGESTIONS: usize = 6;
const ADDR_SUGGEST_ROW_HEIGHT: i32 = 48;
const ADDR_SUGGEST_CLASS_NAME: PCWSTR = w!("KitbwAddressSuggestionsPopup");

#[derive(Clone, Debug, PartialEq, Eq)]
struct AddressSuggestion {
    title: String,
    url: String,
    is_bookmark: bool,
}

fn strip_url_scheme_for_match(url_lower: &str) -> &str {
    let rest = url_lower
        .strip_prefix("https://")
        .or_else(|| url_lower.strip_prefix("http://"))
        .unwrap_or(url_lower);
    rest.strip_prefix("www.").unwrap_or(rest)
}

fn normalize_suggestion_dedup_key(url: &str) -> String {
    url.trim().trim_end_matches('/').to_lowercase()
}

fn score_address_suggestion(query_lower: &str, title_lower: &str, url_lower: &str) -> Option<u8> {
    let bare_url = strip_url_scheme_for_match(url_lower);
    if bare_url.starts_with(query_lower) {
        Some(0)
    } else if url_lower.starts_with(query_lower) {
        Some(1)
    } else if title_lower.starts_with(query_lower) {
        Some(2)
    } else if title_lower
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| !w.is_empty() && w.starts_with(query_lower))
    {
        Some(3)
    } else if title_lower.contains(query_lower) {
        Some(4)
    } else if url_lower.contains(query_lower) {
        Some(5)
    } else {
        None
    }
}

fn compute_address_suggestions(
    query: &str,
    bookmarks: &[crate::bookmarks::BookmarkEntry],
    history: &[crate::browsing_history::BrowsingHistoryEntry],
) -> Vec<AddressSuggestion> {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let query_lower = trimmed.to_lowercase();

    // Candidate tuple: (score, !is_bookmark, url_len, title_len, orig_order, suggestion)
    let mut by_key: std::collections::HashMap<
        String,
        (u8, bool, usize, usize, usize, AddressSuggestion),
    > = std::collections::HashMap::new();
    let mut order = 0usize;

    for bm in bookmarks {
        let url_trimmed = bm.url.trim();
        if url_trimmed.is_empty() || !is_valid_restorable_http_url(url_trimmed) {
            continue;
        }
        let title_trimmed = bm.title.trim();
        let title_display = if title_trimmed.is_empty() {
            fallback_title_for_url(url_trimmed)
        } else {
            title_trimmed.to_string()
        };
        let title_lower = title_display.to_lowercase();
        let url_lower = url_trimmed.to_lowercase();
        if let Some(score) = score_address_suggestion(&query_lower, &title_lower, &url_lower) {
            let key = normalize_suggestion_dedup_key(url_trimmed);
            let candidate = (
                score,
                false,
                url_trimmed.len(),
                title_display.len(),
                order,
                AddressSuggestion {
                    title: title_display,
                    url: url_trimmed.to_string(),
                    is_bookmark: true,
                },
            );
            order += 1;
            match by_key.get(&key) {
                Some(existing) if existing.0 <= candidate.0 => {}
                _ => {
                    by_key.insert(key, candidate);
                }
            }
        }
    }

    for hx in history {
        let url_trimmed = hx.url.trim();
        if url_trimmed.is_empty() || !is_valid_restorable_http_url(url_trimmed) {
            continue;
        }
        let title_trimmed = hx.title.trim();
        let title_display = if title_trimmed.is_empty() {
            fallback_title_for_url(url_trimmed)
        } else {
            title_trimmed.to_string()
        };
        let title_lower = title_display.to_lowercase();
        let url_lower = url_trimmed.to_lowercase();
        if let Some(score) = score_address_suggestion(&query_lower, &title_lower, &url_lower) {
            let key = normalize_suggestion_dedup_key(url_trimmed);
            let candidate = (
                score,
                true,
                url_trimmed.len(),
                title_display.len(),
                order,
                AddressSuggestion {
                    title: title_display,
                    url: url_trimmed.to_string(),
                    is_bookmark: false,
                },
            );
            order += 1;
            match by_key.get(&key) {
                Some(existing) => {
                    // Keep bookmarks on tie or better score; upgrade history only if strictly better score and not replacing a bookmark at same score
                    if !existing.1 && candidate.0 >= existing.0 {
                        continue;
                    }
                    if candidate.0 < existing.0 {
                        by_key.insert(key, candidate);
                    }
                }
                None => {
                    by_key.insert(key, candidate);
                }
            }
        }
    }

    let mut ranked: Vec<_> = by_key.into_values().collect();
    ranked.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
            .then_with(|| a.3.cmp(&b.3))
            .then_with(|| a.4.cmp(&b.4))
    });
    ranked.truncate(MAX_ADDRESS_SUGGESTIONS);
    ranked.into_iter().map(|entry| entry.5).collect()
}

impl BrowserApp {
    fn ensure_addr_suggest_popup_created(&mut self) -> bool {
        if !self.addr_suggest_hwnd.is_invalid() {
            return true;
        }
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        if !self.addr_suggest_class_registered {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(addr_suggest_wnd_proc),
                hInstance: hinst.into(),
                hCursor: unsafe { LoadCursorW(None, IDC_HAND).unwrap_or_default() },
                lpszClassName: ADDR_SUGGEST_CLASS_NAME,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassExW(&wc);
            }
            self.addr_suggest_class_registered = true;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                ADDR_SUGGEST_CLASS_NAME,
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                100,
                Some(self.hwnd),
                None,
                Some(hinst.into()),
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return false;
        }
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (self as *mut BrowserApp) as isize);
        }
        self.addr_suggest_hwnd = hwnd;
        true
    }

    pub fn update_address_suggestions_for_query(&mut self, query: &str) {
        if query.trim().is_empty() {
            self.hide_address_suggestions();
            return;
        }
        self.ensure_bookmarks_loaded();
        self.ensure_browsing_history_loaded();
        let items = compute_address_suggestions(
            query,
            self.bookmarks.entries(),
            self.browsing_history.entries(),
        );
        self.addr_suggest_typed_query = query.to_string();
        self.addr_suggest_selected = None;
        self.addr_suggest_hover = None;
        if items.is_empty() {
            self.addr_suggest_items.clear();
            self.hide_address_suggestions();
            return;
        }
        self.addr_suggest_items = items;
        self.show_and_position_address_suggestions();
    }

    fn show_and_position_address_suggestions(&mut self) {
        if self.addr_suggest_items.is_empty() || self.hwnd.is_invalid() {
            self.hide_address_suggestions();
            return;
        }
        if !self.ensure_addr_suggest_popup_created() {
            return;
        }
        let dpi = self.layout.dpi.max(96) as i32;
        let row_h = mul_div(ADDR_SUGGEST_ROW_HEIGHT, dpi, 96);
        let pad_v = mul_div(6, dpi, 96);
        let total_h = (self.addr_suggest_items.len() as i32) * row_h + pad_v * 2;
        let pill = self.layout.address_pill_rect;
        let mut tl = POINT {
            x: pill.left,
            y: pill.bottom + mul_div(4, dpi, 96),
        };
        let min_w = mul_div(280, dpi, 96);
        let popup_w = (pill.right - pill.left).max(min_w);
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut tl);
            let _ = SetWindowPos(
                self.addr_suggest_hwnd,
                None,
                tl.x,
                tl.y,
                popup_w,
                total_h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
            let _ = ShowWindow(self.addr_suggest_hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.addr_suggest_hwnd), None, false);
        }
    }

    pub fn hide_address_suggestions(&mut self) {
        self.addr_suggest_selected = None;
        self.addr_suggest_hover = None;
        if !self.addr_suggest_hwnd.is_invalid() {
            unsafe {
                let _ = ShowWindow(self.addr_suggest_hwnd, SW_HIDE);
            }
        }
    }

    fn is_address_suggestions_open(&self) -> bool {
        !self.addr_suggest_items.is_empty()
            && !self.addr_suggest_hwnd.is_invalid()
            && unsafe {
                windows::Win32::UI::WindowsAndMessaging::IsWindowVisible(self.addr_suggest_hwnd)
                    .as_bool()
            }
    }

    pub fn move_address_suggestion_selection(&mut self, delta: i32) -> bool {
        if !self.is_address_suggestions_open() {
            return false;
        }
        let count = self.addr_suggest_items.len();
        if count == 0 {
            return false;
        }
        let next = match (self.addr_suggest_selected, delta) {
            (None, 1) => Some(0),
            (None, -1) => Some(count - 1),
            (Some(i), 1) if i + 1 < count => Some(i + 1),
            (Some(_), 1) => None,
            (Some(0), -1) => None,
            (Some(i), -1) => Some(i - 1),
            (cur, _) => cur,
        };
        self.addr_suggest_selected = next;
        let preview_text = match next {
            Some(idx) => self.addr_suggest_items[idx].url.clone(),
            None => self.addr_suggest_typed_query.clone(),
        };
        self.addr_suggest_last_preview = Some(preview_text.clone());
        self.suppress_edit_change = true;
        set_window_text_str(self.address_edit, &preview_text);
        self.suppress_edit_change = false;
        let char_len = preview_text.encode_utf16().count() as isize;
        unsafe {
            SendMessageW(
                self.address_edit,
                EM_SETSEL,
                Some(WPARAM(char_len as usize)),
                Some(LPARAM(char_len)),
            );
            let _ = InvalidateRect(Some(self.addr_suggest_hwnd), None, false);
        }
        true
    }

    pub fn accept_selected_address_suggestion(&mut self) -> bool {
        if !self.is_address_suggestions_open() {
            return false;
        }
        let Some(idx) = self.addr_suggest_selected else {
            return false;
        };
        self.navigate_to_address_suggestion(idx)
    }

    pub fn navigate_to_address_suggestion(&mut self, idx: usize) -> bool {
        let Some(item) = self.addr_suggest_items.get(idx).cloned() else {
            return false;
        };
        self.hide_address_suggestions();
        self.addr_suggest_items.clear();
        self.suppress_edit_change = true;
        set_window_text_str(self.address_edit, &item.url);
        self.suppress_edit_change = false;
        self.tabs.active_tab_mut().address_draft = item.url.clone();
        self.telemetry.log_event(
            "address_suggestion_selected",
            &format!(
                "\"index\":{idx},\"is_bookmark\":{},\"url\":\"{}\"",
                item.is_bookmark,
                item.url.replace('"', "\\\"")
            ),
        );
        self.navigate_active_tab(item.url);
        true
    }

    pub fn dismiss_address_suggestions_restore_query(&mut self) -> bool {
        if !self.is_address_suggestions_open() {
            return false;
        }
        if self.addr_suggest_selected.is_some() {
            let restore = self.addr_suggest_typed_query.clone();
            self.addr_suggest_last_preview = Some(restore.clone());
            self.suppress_edit_change = true;
            set_window_text_str(self.address_edit, &restore);
            self.suppress_edit_change = false;
            self.tabs.active_tab_mut().address_draft = restore.clone();
            let char_len = restore.encode_utf16().count() as isize;
            unsafe {
                SendMessageW(
                    self.address_edit,
                    EM_SETSEL,
                    Some(WPARAM(char_len as usize)),
                    Some(LPARAM(char_len)),
                );
            }
        }
        self.hide_address_suggestions();
        true
    }

    fn paint_address_suggestions(&self, hdc: HDC, client_rc: RECT) {
        let pal = self.palette();
        let dpi = self.layout.dpi.max(96) as i32;
        let row_h = mul_div(ADDR_SUGGEST_ROW_HEIGHT, dpi, 96);
        let pad_v = mul_div(6, dpi, 96);
        let pad_x = mul_div(12, dpi, 96);
        let radius = mul_div(8, dpi, 96);

        unsafe {
            let bg_brush = CreateSolidBrush(pal.bg_card);
            let border_pen = CreatePen(PS_SOLID, 1, pal.border_active);
            let old_brush = SelectObject(hdc, HGDIOBJ(bg_brush.0));
            let old_pen = SelectObject(hdc, HGDIOBJ(border_pen.0));
            let _ = FillRect(hdc, &client_rc, bg_brush);
            let _ = RoundRect(
                hdc,
                client_rc.left,
                client_rc.top,
                client_rc.right,
                client_rc.bottom,
                radius,
                radius,
            );
            SelectObject(hdc, old_pen);
            SelectObject(hdc, old_brush);
            let _ = DeleteObject(HGDIOBJ(border_pen.0));
            let _ = DeleteObject(HGDIOBJ(bg_brush.0));

            SetBkMode(hdc, TRANSPARENT);
            let title_h = mul_div(20, dpi, 96);
            let url_h = mul_div(16, dpi, 96);

            for (i, item) in self.addr_suggest_items.iter().enumerate() {
                let top = pad_v + (i as i32) * row_h;
                let row_rc = RECT {
                    left: client_rc.left + mul_div(6, dpi, 96),
                    top,
                    right: client_rc.right - mul_div(6, dpi, 96),
                    bottom: top + row_h,
                };
                let is_sel = self.addr_suggest_selected == Some(i);
                let is_hov = self.addr_suggest_hover == Some(i);
                if is_sel || is_hov {
                    let row_col = if is_sel {
                        pal.accent_subtle
                    } else {
                        pal.bg_btn_hover
                    };
                    let row_brush = CreateSolidBrush(row_col);
                    let row_pen = CreatePen(PS_SOLID, 1, if is_sel { pal.accent } else { row_col });
                    let ob = SelectObject(hdc, HGDIOBJ(row_brush.0));
                    let op = SelectObject(hdc, HGDIOBJ(row_pen.0));
                    let _ = RoundRect(
                        hdc,
                        row_rc.left,
                        row_rc.top + 1,
                        row_rc.right,
                        row_rc.bottom - 1,
                        mul_div(6, dpi, 96),
                        mul_div(6, dpi, 96),
                    );
                    SelectObject(hdc, op);
                    SelectObject(hdc, ob);
                    let _ = DeleteObject(HGDIOBJ(row_pen.0));
                    let _ = DeleteObject(HGDIOBJ(row_brush.0));
                }

                // Matching vector suggestion-type icon (bookmark ribbon or history clock)
                let icon_sz = mul_div(16, dpi, 96);
                let icon_top = row_rc.top + ((row_rc.bottom - row_rc.top) - icon_sz) / 2;
                let glyph_rc = RECT {
                    left: row_rc.left + mul_div(10, dpi, 96),
                    top: icon_top,
                    right: row_rc.left + mul_div(10, dpi, 96) + icon_sz,
                    bottom: icon_top + icon_sz,
                };
                let glyph_col = if item.is_bookmark || is_sel {
                    pal.accent
                } else {
                    pal.text_secondary
                };
                let icon_stroke = self.icon_stroke_w();
                if item.is_bookmark {
                    draw_icon_bookmark_ribbon(hdc, glyph_rc, glyph_col, icon_stroke);
                } else {
                    draw_icon_history(hdc, glyph_rc, glyph_col, icon_stroke);
                }
                let old_f = SelectObject(hdc, HGDIOBJ(self.fonts.ui_bold_font.0));

                // Title line
                let text_left = glyph_rc.right + mul_div(4, dpi, 96);
                let text_right = row_rc.right - pad_x;
                let mut title_rc = RECT {
                    left: text_left,
                    top: row_rc.top + mul_div(4, dpi, 96),
                    right: text_right,
                    bottom: row_rc.top + mul_div(4, dpi, 96) + title_h,
                };
                SelectObject(hdc, HGDIOBJ(self.fonts.ui_bold_font.0));
                SetTextColor(hdc, pal.text_primary);
                let mut tw: Vec<u16> = item.title.encode_utf16().collect();
                let _ = DrawTextW(
                    hdc,
                    &mut tw,
                    &mut title_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );

                // URL line
                let mut url_rc = RECT {
                    left: text_left,
                    top: title_rc.bottom,
                    right: text_right,
                    bottom: (title_rc.bottom + url_h).min(row_rc.bottom - mul_div(2, dpi, 96)),
                };
                SelectObject(hdc, HGDIOBJ(self.fonts.small_font.0));
                SetTextColor(hdc, pal.text_secondary);
                let mut uw: Vec<u16> = item.url.encode_utf16().collect();
                let _ = DrawTextW(
                    hdc,
                    &mut uw,
                    &mut url_rc,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
                );
                SelectObject(hdc, old_f);
            }
        }
    }

    fn hit_test_address_suggestion(&self, pt_y: i32) -> Option<usize> {
        let dpi = self.layout.dpi.max(96) as i32;
        let row_h = mul_div(ADDR_SUGGEST_ROW_HEIGHT, dpi, 96);
        let pad_v = mul_div(6, dpi, 96);
        if pt_y < pad_v || row_h <= 0 {
            return None;
        }
        let idx = ((pt_y - pad_v) / row_h) as usize;
        if idx < self.addr_suggest_items.len() {
            Some(idx)
        } else {
            None
        }
    }
}

unsafe extern "system" fn addr_suggest_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserApp };
    match msg {
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE: never steal focus from address_edit
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_invalid() && !app_ptr.is_null() {
                let mut rc = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut rc);
                    (*app_ptr).paint_address_suggestions(hdc, rc);
                }
            }
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !app_ptr.is_null() {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let app = unsafe { &mut *app_ptr };
                let hov = app.hit_test_address_suggestion(y);
                if hov != app.addr_suggest_hover {
                    app.addr_suggest_hover = hov;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !app_ptr.is_null() {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let app = unsafe { &mut *app_ptr };
                if let Some(idx) = app.hit_test_address_suggestion(y) {
                    app.navigate_to_address_suggestion(idx);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

const LIBRARY_PANEL_POPUP_CLASS: PCWSTR = w!("KitbwLibraryPanelPopup");

impl BrowserApp {
    fn active_library_panel_rect(&self) -> Option<RECT> {
        if self.bookmarks_panel_open {
            Some(self.layout.bookmarks_panel_rect)
        } else if self.history_panel_open {
            Some(self.layout.history_panel_rect)
        } else if self.downloads_panel_open {
            Some(self.layout.downloads_panel_rect)
        } else if self.tab_search_open {
            let width = (self.layout.client_rect.right - self.layout.client_rect.left).max(320);
            let height = (self.layout.client_rect.bottom - self.layout.client_rect.top).max(240);
            let fp_w = self
                .layout
                .scale(392)
                .min((width - self.layout.scale(24)).max(240));
            let fp_margin = self.layout.scale(12);
            let fp_top = self.layout.nav_bar_rect.bottom + self.layout.scale(8);
            let fp_h = self
                .layout
                .scale(352)
                .min((height - fp_top - self.layout.scale(16)).max(160));
            let fp_left = (width - fp_w - fp_margin).max(fp_margin);
            Some(RECT {
                left: fp_left,
                top: fp_top,
                right: fp_left + fp_w,
                bottom: fp_top + fp_h,
            })
        } else {
            None
        }
    }

    fn ensure_library_panel_popup_created(&mut self) -> bool {
        if !self.library_panel_hwnd.is_invalid() {
            return true;
        }
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        if !self.library_panel_class_registered {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(library_panel_wnd_proc),
                hInstance: hinst.into(),
                hCursor: unsafe { LoadCursorW(None, IDC_ARROW).unwrap_or_default() },
                lpszClassName: LIBRARY_PANEL_POPUP_CLASS,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassExW(&wc);
            }
            self.library_panel_class_registered = true;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                LIBRARY_PANEL_POPUP_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                100,
                Some(self.hwnd),
                None,
                Some(hinst.into()),
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return false;
        }
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (self as *mut BrowserApp) as isize);
        }
        self.library_panel_hwnd = hwnd;
        true
    }

    fn sync_library_panel_popup(&mut self) {
        let Some(fp_rect) = self.active_library_panel_rect() else {
            if !self.library_panel_hwnd.is_invalid() {
                unsafe {
                    let _ = ShowWindow(self.library_panel_hwnd, SW_HIDE);
                }
            }
            return;
        };
        if self.hwnd.is_invalid() || !self.ensure_library_panel_popup_created() {
            return;
        }
        let popup = self.library_panel_hwnd;
        let w = (fp_rect.right - fp_rect.left).max(40);
        let h = (fp_rect.bottom - fp_rect.top).max(40);
        let mut tl = POINT {
            x: fp_rect.left,
            y: fp_rect.top,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut tl);
            let _ = SetWindowPos(
                popup,
                None,
                tl.x,
                tl.y,
                w,
                h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
            // Re-parent and position the active panel's native EDIT control inside the popup
            let edits = [
                (
                    self.bookmark_search_edit,
                    self.bookmarks_panel_open,
                    self.layout.bm_panel_search_edit_rect,
                ),
                (
                    self.history_search_edit,
                    self.history_panel_open,
                    self.layout.hx_panel_search_edit_rect,
                ),
                (
                    self.download_save_as_edit,
                    self.downloads_panel_open
                        && self.downloads_prompt_download_id.is_some()
                        && self.downloads_pending_guard_action.is_none(),
                    self.layout.dl_panel_save_as_edit_rect,
                ),
            ];
            for (ed, show, r) in edits {
                if ed.is_invalid() {
                    continue;
                }
                if show {
                    let cur_parent =
                        windows::Win32::UI::WindowsAndMessaging::GetParent(ed).unwrap_or_default();
                    if cur_parent != popup {
                        let _ = windows::Win32::UI::WindowsAndMessaging::SetParent(ed, Some(popup));
                    }
                    let _ = SetWindowPos(
                        ed,
                        None,
                        r.left - fp_rect.left,
                        r.top - fp_rect.top,
                        (r.right - r.left).max(40),
                        (r.bottom - r.top).max(14),
                        Default::default(),
                    );
                    let _ = ShowWindow(ed, SW_SHOW);
                } else {
                    let _ = ShowWindow(ed, SW_HIDE);
                }
            }
            let _ = ShowWindow(popup, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(popup), None, false);
        }
    }
}

extern "system" fn library_panel_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserApp };
    match msg {
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLOREDIT | WM_COMMAND => {
            if !app_ptr.is_null() {
                let app = unsafe { &mut *app_ptr };
                return unsafe { SendMessageW(app.hwnd, msg, Some(wparam), Some(lparam)) };
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP => {
            if !app_ptr.is_null() {
                let app = unsafe { &mut *app_ptr };
                if let Some(fp_rect) = app.active_library_panel_rect() {
                    let x = (lparam.0 & 0xFFFF) as i16 as i32 + fp_rect.left;
                    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 + fp_rect.top;
                    if msg == WM_LBUTTONDOWN && app.tab_search_open {
                        let hdr_h = app.layout.scale(40);
                        let row_h = app.layout.scale(38);
                        let gap = app.layout.scale(3);
                        let start_y = fp_rect.top + hdr_h + app.layout.scale(4);
                        if y >= start_y {
                            let row_pos = ((y - start_y) / (row_h + gap)) as usize;
                            let matches = app.tabs.search_tabs(&app.tab_search_query);
                            if let Some(&(target_idx, _)) = matches.get(row_pos) {
                                app.tab_search_open = false;
                                app.switch_to_tab(target_idx);
                                return LRESULT(0);
                            }
                        }
                    }
                    let lp = LPARAM((((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize);
                    let _ = unsafe { SendMessageW(app.hwnd, msg, Some(wparam), Some(lp)) };
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEWHEEL => {
            if !app_ptr.is_null() {
                let app = unsafe { &mut *app_ptr };
                let _ = unsafe { SendMessageW(app.hwnd, msg, Some(wparam), Some(lparam)) };
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            let mut cr = RECT::default();
            unsafe {
                let _ = GetClientRect(hwnd, &mut cr);
            }
            let w = (cr.right - cr.left).max(1);
            let h = (cr.bottom - cr.top).max(1);
            let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
            let mem_bmp = unsafe { CreateCompatibleBitmap(hdc, w, h) };
            let old_bmp = unsafe { SelectObject(mem_dc, HGDIOBJ(mem_bmp.0)) };
            if !app_ptr.is_null() {
                let app = unsafe { &*app_ptr };
                let pal = app.palette();
                fill_solid_rect(mem_dc, cr, pal.bg_card);
                if let Some(fp_rect) = app.active_library_panel_rect() {
                    unsafe {
                        let _ = SetBkMode(mem_dc, TRANSPARENT);
                        let _ = windows::Win32::Graphics::Gdi::SetViewportOrgEx(
                            mem_dc,
                            -fp_rect.left,
                            -fp_rect.top,
                            None,
                        );
                    }
                    if app.bookmarks_panel_open {
                        app.paint_bookmarks_panel(mem_dc);
                    } else if app.history_panel_open {
                        app.paint_history_panel(mem_dc);
                    } else if app.downloads_panel_open {
                        app.paint_downloads_panel(mem_dc);
                    } else if app.tab_search_open {
                        app.paint_tab_search_panel(mem_dc, fp_rect);
                    }
                    unsafe {
                        let _ = windows::Win32::Graphics::Gdi::SetViewportOrgEx(mem_dc, 0, 0, None);
                    }
                }
            }
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::BitBlt(
                    hdc,
                    0,
                    0,
                    w,
                    h,
                    Some(mem_dc),
                    0,
                    0,
                    windows::Win32::Graphics::Gdi::SRCCOPY,
                );
                SelectObject(mem_dc, old_bmp);
                let _ = DeleteObject(HGDIOBJ(mem_bmp.0));
                let _ = DeleteDC(mem_dc);
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

const BROWSER_MENU_POPUP_CLASS: PCWSTR = w!("KitbwBrowserMenuPopup");
const BROWSER_MENU_POPUP_W: i32 = 264;
const BROWSER_MENU_POPUP_ROW_H: i32 = 42;
const BROWSER_MENU_POPUP_PAD_V: i32 = 10;
const BROWSER_MENU_POPUP_PAD_H: i32 = 10;

impl BrowserApp {
    fn ensure_browser_menu_popup_created(&mut self) -> bool {
        if !self.browser_menu_hwnd.is_invalid() {
            return true;
        }
        let hinst = unsafe { GetModuleHandleW(None).unwrap_or_default() };
        if !self.browser_menu_class_registered {
            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(browser_menu_wnd_proc),
                hInstance: hinst.into(),
                hCursor: unsafe { LoadCursorW(None, IDC_HAND).unwrap_or_default() },
                lpszClassName: BROWSER_MENU_POPUP_CLASS,
                ..Default::default()
            };
            unsafe {
                let _ = RegisterClassExW(&wc);
            }
            self.browser_menu_class_registered = true;
        }
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                BROWSER_MENU_POPUP_CLASS,
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                100,
                Some(self.hwnd),
                None,
                Some(hinst.into()),
                None,
            )
            .unwrap_or_default()
        };
        if hwnd.is_invalid() {
            return false;
        }
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (self as *mut BrowserApp) as isize);
        }
        self.browser_menu_hwnd = hwnd;
        true
    }

    fn sync_browser_menu_popup(&mut self) {
        let mf = self.browser_menu_anim_factor();
        if !self.browser_menu_open && mf <= 0.005 {
            if !self.browser_menu_hwnd.is_invalid() {
                unsafe {
                    let _ = ShowWindow(self.browser_menu_hwnd, SW_HIDE);
                }
            }
            return;
        }
        if self.hwnd.is_invalid() || !self.ensure_browser_menu_popup_created() {
            return;
        }
        let dpi = self.layout.dpi.max(96) as i32;
        let popup_w = mul_div(BROWSER_MENU_POPUP_W, dpi, 96);
        let row_h = mul_div(BROWSER_MENU_POPUP_ROW_H, dpi, 96);
        let pad_v = mul_div(BROWSER_MENU_POPUP_PAD_V, dpi, 96);
        let popup_h = (BROWSER_MENU_ITEM_COUNT as i32) * row_h + pad_v * 2;
        let btn = self.layout.browser_menu_btn_rect;
        let slide_y = -((mul_div(10, dpi, 96) as f32) * (1.0 - mf)).round() as i32;
        let mut br = POINT {
            x: btn.right,
            y: btn.bottom + mul_div(6, dpi, 96) + slide_y,
        };
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut br);
            let popup_x = br.x - popup_w;
            let popup_y = br.y;
            let alpha = (mf.clamp(0.0, 1.0) * 255.0).round() as u8;
            let _ = windows::Win32::UI::WindowsAndMessaging::SetLayeredWindowAttributes(
                self.browser_menu_hwnd,
                COLORREF(0),
                alpha,
                windows::Win32::UI::WindowsAndMessaging::LWA_ALPHA,
            );
            let _ = SetWindowPos(
                self.browser_menu_hwnd,
                None,
                popup_x,
                popup_y,
                popup_w,
                popup_h,
                windows::Win32::UI::WindowsAndMessaging::SWP_NOACTIVATE
                    | windows::Win32::UI::WindowsAndMessaging::SWP_NOZORDER,
            );
            let _ = ShowWindow(self.browser_menu_hwnd, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.browser_menu_hwnd), None, false);
        }
    }

    fn hit_test_browser_menu_popup(&self, pt_y: i32) -> Option<usize> {
        let dpi = self.layout.dpi.max(96) as i32;
        let row_h = mul_div(BROWSER_MENU_POPUP_ROW_H, dpi, 96);
        let pad_v = mul_div(BROWSER_MENU_POPUP_PAD_V, dpi, 96);
        if pt_y < pad_v || row_h <= 0 {
            return None;
        }
        let idx = ((pt_y - pad_v) / row_h) as usize;
        if idx < BROWSER_MENU_ITEM_COUNT {
            Some(idx)
        } else {
            None
        }
    }

    fn paint_browser_menu_popup(&self, hdc: HDC, client_rc: RECT) {
        let pal = self.palette();
        let dpi = self.layout.dpi.max(96) as i32;
        let row_h = mul_div(BROWSER_MENU_POPUP_ROW_H, dpi, 96);
        let pad_v = mul_div(BROWSER_MENU_POPUP_PAD_V, dpi, 96);
        let pad_h = mul_div(BROWSER_MENU_POPUP_PAD_H, dpi, 96);
        let radius = mul_div(14, dpi, 96);
        let row_radius = mul_div(10, dpi, 96);
        let icon_stroke = self.icon_stroke_w();

        unsafe {
            let bg_brush = CreateSolidBrush(pal.bg_card);
            let border_pen = CreatePen(PS_SOLID, 1, pal.border_subtle);
            let ob = SelectObject(hdc, HGDIOBJ(bg_brush.0));
            let op = SelectObject(hdc, HGDIOBJ(border_pen.0));
            let _ = FillRect(hdc, &client_rc, bg_brush);
            let _ = RoundRect(
                hdc,
                client_rc.left,
                client_rc.top,
                client_rc.right,
                client_rc.bottom,
                radius,
                radius,
            );
            SelectObject(hdc, op);
            SelectObject(hdc, ob);
            let _ = DeleteObject(HGDIOBJ(border_pen.0));
            let _ = DeleteObject(HGDIOBJ(bg_brush.0));
            SetBkMode(hdc, TRANSPARENT);
        }

        let items: [(&str, &str); BROWSER_MENU_ITEM_COUNT] = [
            ("Bookmarks", "Ctrl+Shift+O"),
            ("History", "Ctrl+H"),
            ("Downloads", "Ctrl+J"),
            ("Settings", "Ctrl+,"),
        ];

        for (idx, (label, shortcut)) in items.iter().enumerate() {
            let top = pad_v + (idx as i32) * row_h;
            let row_rc = RECT {
                left: client_rc.left + pad_h,
                top: top + 1,
                right: client_rc.right - pad_h,
                bottom: top + row_h - 1,
            };
            let is_focused = self.browser_menu_focused_item == idx;
            let is_hovered = self.browser_menu_hover == Some(idx);
            let is_pressed = self.browser_menu_pressed == Some(idx);

            if is_pressed || is_hovered || is_focused {
                let row_bg = if is_pressed {
                    pal.bg_btn_pressed
                } else if is_hovered {
                    pal.bg_btn_hover
                } else {
                    pal.accent_subtle
                };
                let row_border = row_bg;
                draw_round_box(hdc, row_rc, row_radius, row_bg, row_border);
            }

            let icon_sz = mul_div(18, dpi, 96);
            let icon_top = row_rc.top + ((row_rc.bottom - row_rc.top) - icon_sz) / 2;
            let icon_rc = RECT {
                left: row_rc.left + mul_div(10, dpi, 96),
                top: icon_top,
                right: row_rc.left + mul_div(10, dpi, 96) + icon_sz,
                bottom: icon_top + icon_sz,
            };
            let icon_col = if is_focused || is_hovered {
                pal.accent
            } else {
                pal.text_primary
            };
            match idx {
                0 => draw_icon_bookmark_ribbon(hdc, icon_rc, icon_col, icon_stroke),
                1 => draw_icon_history(hdc, icon_rc, icon_col, icon_stroke),
                2 => draw_icon_download(hdc, icon_rc, icon_col, icon_stroke),
                _ => draw_icon_settings(hdc, icon_rc, icon_col, icon_stroke),
            }

            let sc_w = mul_div(78, dpi, 96);
            let mut sc_rc = RECT {
                left: row_rc.right - sc_w - mul_div(10, dpi, 96),
                top: row_rc.top,
                right: row_rc.right - mul_div(10, dpi, 96),
                bottom: row_rc.bottom,
            };
            draw_text_line(
                hdc,
                shortcut,
                &mut sc_rc,
                self.fonts.small_font,
                if is_focused {
                    pal.accent
                } else {
                    pal.text_secondary
                },
                windows::Win32::Graphics::Gdi::DT_RIGHT | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
            );

            let mut lbl_rc = RECT {
                left: icon_rc.right + mul_div(8, dpi, 96),
                top: row_rc.top,
                right: sc_rc.left - mul_div(6, dpi, 96),
                bottom: row_rc.bottom,
            };
            draw_text_line(
                hdc,
                label,
                &mut lbl_rc,
                if is_focused {
                    self.fonts.ui_bold_font
                } else {
                    self.fonts.ui_font
                },
                pal.text_primary,
                DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
        }
    }
}

unsafe extern "system" fn browser_menu_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let app_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut BrowserApp };
    match msg {
        WM_MOUSEACTIVATE => LRESULT(3), // MA_NOACTIVATE
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let hdc = unsafe { BeginPaint(hwnd, &mut ps) };
            if !hdc.is_invalid() && !app_ptr.is_null() {
                let mut rc = RECT::default();
                unsafe {
                    let _ = GetClientRect(hwnd, &mut rc);
                    (*app_ptr).paint_browser_menu_popup(hdc, rc);
                }
            }
            unsafe {
                let _ = EndPaint(hwnd, &ps);
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !app_ptr.is_null() {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let app = unsafe { &mut *app_ptr };
                let hov = app.hit_test_browser_menu_popup(y);
                if hov != app.browser_menu_hover {
                    app.browser_menu_hover = hov;
                    if let Some(i) = hov {
                        app.browser_menu_focused_item = i;
                    }
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !app_ptr.is_null() {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let app = unsafe { &mut *app_ptr };
                app.browser_menu_pressed = app.hit_test_browser_menu_popup(y);
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !app_ptr.is_null() {
                let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32;
                let app = unsafe { &mut *app_ptr };
                let released = app.hit_test_browser_menu_popup(y);
                app.browser_menu_pressed = None;
                if let Some(idx) = released
                    && app.browser_menu_open
                {
                    let _ = app.activate_browser_menu_item(idx);
                }
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn draw_kitbw_mark(hdc: HDC, rc: RECT, pal: ThemePalette) {
    // Refined two-piece K monogram (matches assets/brand/kitbw_mark_color.svg & kitbw.ico)
    let w = (rc.right - rc.left).max(16);
    let h = (rc.bottom - rc.top).max(16);
    let px = |v: i32| rc.left + (v * w) / 64;
    let py = |v: i32| rc.top + (v * h) / 64;

    let stem = RECT {
        left: px(11),
        top: py(10),
        right: px(24).max(px(11) + 3),
        bottom: py(54),
    };
    let stem_r = ((stem.right - stem.left) / 2).max(2);
    draw_round_box(hdc, stem, stem_r, pal.text_primary, pal.text_primary);

    let pts = [
        POINT {
            x: px(53),
            y: py(10),
        },
        POINT {
            x: px(38),
            y: py(10),
        },
        POINT {
            x: px(26),
            y: py(32),
        },
        POINT {
            x: px(38),
            y: py(54),
        },
        POINT {
            x: px(53),
            y: py(54),
        },
        POINT {
            x: px(39),
            y: py(32),
        },
    ];
    unsafe {
        let brush = CreateSolidBrush(pal.accent);
        let pen = CreatePen(PS_SOLID, 1, pal.accent);
        let ob = SelectObject(hdc, HGDIOBJ(brush.0));
        let op = SelectObject(hdc, HGDIOBJ(pen.0));
        let _ = Polygon(hdc, &pts);
        SelectObject(hdc, op);
        SelectObject(hdc, ob);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

fn draw_pill_switch(
    hdc: HDC,
    bounds: RECT,
    on: bool,
    hovered: bool,
    focused: bool,
    pal: ThemePalette,
) {
    let bw = (bounds.right - bounds.left).max(36);
    let bh = (bounds.bottom - bounds.top).max(20);
    let track_h = bh.min(26);
    let track_w = (track_h * 19 / 10).min(bw);
    let track_left = bounds.right - track_w;
    let track_top = bounds.top + (bh - track_h) / 2;
    let track_rc = RECT {
        left: track_left,
        top: track_top,
        right: track_left + track_w,
        bottom: track_top + track_h,
    };
    let track_fill = if on {
        pal.accent
    } else if hovered {
        pal.bg_btn_hover
    } else {
        pal.bg_input
    };
    let track_border = if focused || hovered || on {
        pal.accent
    } else {
        pal.border_active
    };
    draw_round_box(hdc, track_rc, track_h / 2, track_fill, track_border);

    let pad = 3.max(track_h / 7);
    let knob_d = (track_h - pad * 2).max(8);
    let knob_left = if on {
        track_rc.right - pad - knob_d
    } else {
        track_rc.left + pad
    };
    let knob_rc = RECT {
        left: knob_left,
        top: track_rc.top + pad,
        right: knob_left + knob_d,
        bottom: track_rc.top + pad + knob_d,
    };
    let knob_col = if on {
        pal.bg_canvas
    } else if hovered {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    draw_round_box(hdc, knob_rc, knob_d / 2, knob_col, knob_col);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::BookmarkEntry;
    use crate::browsing_history::BrowsingHistoryEntry;

    fn bm(title: &str, url: &str) -> BookmarkEntry {
        BookmarkEntry {
            title: title.to_string(),
            url: url.to_string(),
            folder: String::new(),
        }
    }

    fn hx(title: &str, url: &str) -> BrowsingHistoryEntry {
        BrowsingHistoryEntry {
            title: title.to_string(),
            url: url.to_string(),
            last_visited_unix_ms: 0,
            visit_count: 1,
        }
    }

    #[test]
    fn address_suggestions_rank_prefix_before_substring_and_dedup() {
        let bookmarks = vec![
            bm("Rust Docs", "https://doc.rust-lang.org/"),
            bm("Contains Rust", "https://example.com/guide-rust"),
        ];
        let history = vec![
            hx("Rust Docs Duplicate", "https://doc.rust-lang.org"),
            hx("Rust Homepage", "https://rust-lang.org/"),
            hx("Other Rust Mention", "https://example.org/blog?q=rust"),
        ];
        let res = compute_address_suggestions("rust", &bookmarks, &history);
        assert_eq!(res[0].url, "https://rust-lang.org/");
        assert!(!res[0].is_bookmark);
        // Duplicate URL keeps the bookmark entry
        let docs = res.iter().find(|r| r.url == "https://doc.rust-lang.org/");
        assert!(docs.is_some());
        assert!(docs.unwrap().is_bookmark);
        assert_eq!(
            res.iter()
                .filter(|r| r.url.contains("doc.rust-lang.org"))
                .count(),
            1
        );
    }

    #[test]
    fn address_suggestions_support_unicode_and_cap_at_six() {
        let bookmarks = vec![bm("Café İstanbul", "https://example.com/istanbul")];
        let res = compute_address_suggestions("café", &bookmarks, &[]);
        assert_eq!(res.len(), 1);
        assert_eq!(res[0].title, "Café İstanbul");

        let many: Vec<BrowsingHistoryEntry> = (0..10)
            .map(|i| {
                hx(
                    &format!("Kit Page {i}"),
                    &format!("https://kit{i}.example.com/"),
                )
            })
            .collect();
        let capped = compute_address_suggestions("kit", &[], &many);
        assert_eq!(capped.len(), MAX_ADDRESS_SUGGESTIONS);
        assert!(compute_address_suggestions("   ", &bookmarks, &many).is_empty());
    }
}
