#![windows_subsystem = "windows"]

mod config;
mod crypto;
mod guard;
mod hook;
mod state;

use hook::*;
use state::{Mode, Shared, Token, KEY_SOLO, M_ALT, M_CTRL, M_SHIFT, M_WIN};
use std::cell::RefCell;
use std::sync::atomic::Ordering;
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::*;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::System::Shutdown::LockWorkStation;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const TIMER_TICK: usize = 1;
const TIMER_EXIT: usize = 2;
const SETUP_ALPHA: u8 = 170;

struct Ui {
    overlay: HWND,
    panel: HWND,
    setup: bool,
    cfg: Option<config::Config>,
    vdesk: Option<guard::VDesk>,
    desk_bad_ticks: u32,
    desk_fired: bool,
    vdesk_fired: bool,
    session_locked: bool,
    alpha: u8,
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

fn ui<R>(f: impl FnOnce(&mut Ui) -> R) -> R {
    UI.with(|u| f(u.borrow_mut().as_mut().expect("ui")))
}

pub fn fatal(msg: &str) -> ! {
    let text = HSTRING::from(msg);
    unsafe {
        MessageBoxW(None, &text, w!("Trava PC"), MB_ICONERROR | MB_OK);
    }
    std::process::exit(1);
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _mutex = CreateMutexW(None, false, w!("Local\\TravaPC.Instancia"));
        if GetLastError() == ERROR_ALREADY_EXISTS {
            return;
        }
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }

    let force_setup = std::env::args()
        .skip(1)
        .any(|a| matches!(a.to_lowercase().as_str(), "--configurar" | "/configurar" | "--setup"));
    let test_secs: Option<u32> = std::env::args()
        .skip_while(|a| a != "--teste")
        .nth(1)
        .and_then(|n| n.parse().ok())
        .map(|n: u32| n.clamp(3, 60));
    let cfg = config::load();
    let setup = force_setup || cfg.is_none();

    let seq_len = cfg.as_ref().map(|c| c.seq_len).unwrap_or(0);
    let mode = if setup { Mode::SetupSeq1 } else { Mode::Locked };
    state::init(Shared::new(mode, seq_len));

    if !setup {
        guard::protect_process();
        unsafe {
            SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED);
        }
    }

    let opacity = cfg.as_ref().map(|c| c.opacity).unwrap_or(1);
    let alpha = if setup { SETUP_ALPHA } else { opacity.max(1) };
    let (overlay, panel) = unsafe { create_windows(alpha, !setup && !has_touchscreen()) };
    PANEL.store(panel.0 as isize, Ordering::Relaxed);

    UI.with(|u| {
        *u.borrow_mut() = Some(Ui {
            overlay,
            panel,
            setup,
            cfg,
            vdesk: if setup { None } else { Some(guard::VDesk::new()) },
            desk_bad_ticks: 0,
            desk_fired: false,
            vdesk_fired: false,
            session_locked: false,
            alpha,
        })
    });

    hook::start(!setup);

    unsafe {
        if !setup {
            guard::disable_edge_gestures(overlay);
            let _ = WTSRegisterSessionNotification(panel, NOTIFY_FOR_THIS_SESSION);
        }
        relayout();
        SetTimer(Some(panel), TIMER_TICK, 150, None);
        if let Some(n) = test_secs {
            SetTimer(Some(panel), TIMER_EXIT, n * 1000, None);
        }

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn has_touchscreen() -> bool {
    const NID_INTEGRATED_TOUCH: i32 = 0x01;
    const NID_EXTERNAL_TOUCH: i32 = 0x02;
    unsafe { GetSystemMetrics(SM_DIGITIZER) & (NID_INTEGRATED_TOUCH | NID_EXTERNAL_TOUCH) != 0 }
}

/// Sem touchscreen a camada deixa o mouse "passar": o cursor muda de forma e os
/// efeitos de hover funcionam normalmente; só os cliques são descartados pelo hook.
unsafe fn create_windows(alpha: u8, click_through: bool) -> (HWND, HWND) {
    let hinst: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();

    let overlay_class = WNDCLASSW {
        lpfnWndProc: Some(overlay_proc),
        hInstance: hinst,
        lpszClassName: w!("TravaPC.Overlay"),
        hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    let panel_class = WNDCLASSW {
        lpfnWndProc: Some(panel_proc),
        hInstance: hinst,
        lpszClassName: w!("TravaPC.Painel"),
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        ..Default::default()
    };
    RegisterClassW(&overlay_class);
    RegisterClassW(&panel_class);

    let (x, y, w, h) = virtual_screen();
    let overlay = CreateWindowExW(
        WS_EX_TOPMOST
            | WS_EX_TOOLWINDOW
            | WS_EX_LAYERED
            | WS_EX_NOACTIVATE
            | if click_through { WS_EX_TRANSPARENT } else { WINDOW_EX_STYLE(0) },
        w!("TravaPC.Overlay"),
        w!("Trava PC"),
        WS_POPUP,
        x,
        y,
        w,
        h,
        None,
        None,
        Some(hinst),
        None,
    )
    .unwrap_or_else(|_| fatal("Falha ao criar a janela de bloqueio."));
    let _ = SetLayeredWindowAttributes(overlay, COLORREF(0), alpha, LWA_ALPHA);
    let _ = ShowWindow(overlay, SW_SHOWNOACTIVATE);

    let panel = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
        w!("TravaPC.Painel"),
        w!("Trava PC"),
        WS_POPUP,
        0,
        0,
        10,
        10,
        None,
        None,
        Some(hinst),
        None,
    )
    .unwrap_or_else(|_| fatal("Falha ao criar o painel."));
    let _ = ShowWindow(panel, SW_SHOWNOACTIVATE);
    (overlay, panel)
}

fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    }
}

fn scale(hwnd: HWND) -> f32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn relayout() {
    let (overlay, panel, opacity, cur_alpha, notice) = ui(|u| {
        let c = u.cfg.as_ref();
        (
            u.overlay,
            u.panel,
            c.map(|c| c.opacity).unwrap_or(1),
            u.alpha,
            c.is_some_and(|c| !c.message.trim().is_empty()),
        )
    });
    let mode = state::with(|s| s.mode);
    let s = scale(panel);
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };

    let alpha = if mode == Mode::Locked { opacity.max(1) } else { SETUP_ALPHA };
    unsafe {
        if alpha != cur_alpha {
            let _ = SetLayeredWindowAttributes(overlay, COLORREF(0), alpha, LWA_ALPHA);
            ui(|u| u.alpha = alpha);
        }
    }

    // Bloqueado e discreto: o painel some por completo (só o overlay escuro, opcional).
    if mode == Mode::Locked && !notice {
        unsafe {
            let _ = ShowWindow(panel, SW_HIDE);
        }
        return;
    }

    let (w, h, x, y) = if mode == Mode::Locked {
        let w = (440.0 * s) as i32;
        let h = (46.0 * s) as i32;
        (w, h, (sw - w) / 2, (14.0 * s) as i32)
    } else {
        let w = (600.0 * s) as i32;
        let h = (260.0 * s) as i32;
        (w, h, (sw - w) / 2, (sh - h) / 2)
    };
    unsafe {
        let _ = SetWindowPos(panel, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_SHOWWINDOW);
        let _ = InvalidateRect(Some(panel), None, false);
    }
}

fn tick() {
    let (overlay, panel, setup) = ui(|u| (u.overlay, u.panel, u.setup));
    unsafe {
        let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE;
        let _ = SetWindowPos(overlay, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(panel, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
    }
    if !setup {
        watch_escape_routes(overlay);
    }
}

/// Ctrl+Alt+Del (ou qualquer troca para a área segura) e troca de área de trabalho
/// virtual bloqueiam o Windows na hora: daí só volta com a senha do Windows.
fn watch_escape_routes(overlay: HWND) {
    let session_locked = ui(|u| u.session_locked);
    if session_locked {
        return;
    }
    let desk_ok = guard::input_desktop_is_default();
    let lock_now = ui(|u| {
        if desk_ok {
            u.desk_bad_ticks = 0;
            u.desk_fired = false;
            false
        } else {
            u.desk_bad_ticks += 1;
            if u.desk_bad_ticks >= 2 && !u.desk_fired {
                u.desk_fired = true;
                true
            } else {
                false
            }
        }
    });
    let lock_vdesk = desk_ok
        && ui(|u| {
            let on = u.vdesk.as_ref().is_none_or(|v| v.on_current(overlay));
            if on {
                u.vdesk_fired = false;
                false
            } else if !u.vdesk_fired {
                u.vdesk_fired = true;
                true
            } else {
                false
            }
        });
    if lock_now || lock_vdesk {
        unsafe {
            let _ = LockWorkStation();
        }
    }
}

/// Chamado a cada tecla no modo bloqueado, quando a janela deslizante está cheia.
/// Se bater com a sequência secreta, destrava (encerra). Senão, silêncio total.
fn check() {
    let candidate = state::with(|s| state::seq_to_string(&s.buf));
    let ok = ui(|u| {
        let c = u.cfg.as_ref().expect("cfg");
        crypto::verify(&candidate, &c.salt, c.iters, &c.hash)
    });
    drop(candidate);
    if ok {
        std::process::exit(0);
    }
}

fn save_setup() {
    let (seq_len, serialized) = state::with(|s| {
        let len = s.seq1.len();
        let ser = state::seq_to_string(&s.seq1);
        s.clear_seq1();
        s.clear_buf();
        (len, ser)
    });
    let (opacity, message) = ui(|u| match &u.cfg {
        Some(c) => (c.opacity, c.message.clone()),
        None => (1, String::new()),
    });
    let salt = crypto::random_salt();
    let hash = crypto::derive(&serialized, &salt, crypto::ITERATIONS).to_vec();
    drop(serialized);
    let cfg = config::Config { seq_len, salt, hash, iters: crypto::ITERATIONS, opacity, message };
    if let Err(e) = config::save(&cfg) {
        state::with(|s| {
            s.mode = Mode::SetupSeq1;
            s.msg = format!("Erro ao salvar: {e}");
        });
        relayout();
        return;
    }
    relayout();
    let panel = ui(|u| u.panel);
    unsafe {
        SetTimer(Some(panel), TIMER_EXIT, 3500, None);
    }
}

unsafe extern "system" fn overlay_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CLOSE => LRESULT(0),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe extern "system" fn panel_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CLOSE => LRESULT(0),
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_TIMER if wp.0 == TIMER_TICK => {
            tick();
            LRESULT(0)
        }
        WM_TIMER if wp.0 == TIMER_EXIT => std::process::exit(0),
        WM_APP_REDRAW => {
            relayout();
            LRESULT(0)
        }
        WM_APP_CHECK => {
            check();
            LRESULT(0)
        }
        WM_APP_SAVE => {
            save_setup();
            LRESULT(0)
        }
        WM_APP_CANCEL => std::process::exit(0),
        WM_DISPLAYCHANGE | WM_DPICHANGED => {
            let overlay = ui(|u| u.overlay);
            let (x, y, w, h) = virtual_screen();
            let _ = SetWindowPos(overlay, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE);
            relayout();
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            match wp.0 as u32 {
                WTS_SESSION_LOCK => ui(|u| u.session_locked = true),
                WTS_SESSION_UNLOCK => {
                    // Quem desbloqueou o Windows já provou ser o dono do PC.
                    std::process::exit(0);
                }
                _ => {}
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

/// Rótulo legível de um atalho: "Alt + Tab", "⊞ Win", "Ctrl + F5", "A"...
fn token_label(t: &Token) -> String {
    // Modificadora tocada sozinha.
    if t.key & 0xF000 == KEY_SOLO {
        let bit = (t.key & 0x0F) as u8;
        return match bit {
            M_WIN => "⊞ Win".into(),
            M_CTRL => "Ctrl".into(),
            M_ALT => "Alt".into(),
            M_SHIFT => "Shift".into(),
            _ => "?".into(),
        };
    }
    let mut parts: Vec<String> = Vec::new();
    for (bitv, name) in [(M_CTRL, "Ctrl"), (M_ALT, "Alt"), (M_SHIFT, "Shift"), (M_WIN, "⊞ Win")] {
        if t.mods & bitv != 0 {
            parts.push(name.into());
        }
    }
    let vk = t.key as u32;
    let key = unsafe {
        let scan = MapVirtualKeyW(vk, MAPVK_VK_TO_VSC);
        let extended = matches!(
            VIRTUAL_KEY(t.key),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_INSERT | VK_DELETE | VK_HOME | VK_END | VK_PRIOR | VK_NEXT
                | VK_DIVIDE | VK_NUMLOCK | VK_SNAPSHOT | VK_APPS
        );
        let lparam = ((scan as i32) << 16) | if extended { 1 << 24 } else { 0 };
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW(lparam, &mut buf);
        if n > 0 {
            String::from_utf16_lossy(&buf[..n as usize])
        } else {
            format!("Tecla {vk}")
        }
    };
    parts.push(key);
    parts.join(" + ")
}

struct Fonts {
    title: HFONT,
    body: HFONT,
    small: HFONT,
}

unsafe fn font(px: f32, weight: i32) -> HFONT {
    CreateFontW(
        -(px as i32),
        0,
        0,
        0,
        weight,
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        (DEFAULT_PITCH.0 | FF_SWISS.0) as u32,
        w!("Segoe UI"),
    )
}

unsafe fn text(hdc: HDC, f: HFONT, color: COLORREF, rc: RECT, s: &str, flags: DRAW_TEXT_FORMAT) {
    if s.is_empty() {
        return;
    }
    let mut w: Vec<u16> = s.encode_utf16().collect();
    let mut rc = rc;
    SelectObject(hdc, f.into());
    SetTextColor(hdc, color);
    DrawTextW(hdc, &mut w, &mut rc, flags | DT_NOPREFIX);
}

struct View {
    mode: Mode,
    tokens: Vec<Token>,
    msg: String,
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc = RECT::default();
    let _ = GetClientRect(hwnd, &mut rc);
    let (w, h) = (rc.right, rc.bottom);

    let mem = CreateCompatibleDC(Some(hdc));
    let bmp = CreateCompatibleBitmap(hdc, w, h);
    let old_bmp = SelectObject(mem, bmp.into());

    let v = state::with(|s| View { mode: s.mode, tokens: s.buf.clone(), msg: s.msg.clone() });
    let message = ui(|u| u.cfg.as_ref().map(|c| c.message.clone()).unwrap_or_default());

    let sc = scale(hwnd);
    let px = |v: f32| (v * sc) as i32;
    let bg = CreateSolidBrush(rgb(24, 24, 30));
    FillRect(mem, &rc, bg);
    let _ = DeleteObject(bg.into());
    let accent = if v.mode.is_setup() { rgb(80, 140, 255) } else { rgb(230, 80, 80) };
    let border = CreateSolidBrush(accent);
    let edge = px(3.0).max(1);
    FillRect(mem, &RECT { left: 0, top: 0, right: w, bottom: edge }, border);
    let _ = DeleteObject(border.into());
    SetBkMode(mem, TRANSPARENT);

    let f = Fonts {
        title: font(24.0 * sc, 600),
        body: font(17.0 * sc, 400),
        small: font(14.0 * sc, 400),
    };
    let white = rgb(240, 240, 245);
    let gray = rgb(150, 150, 165);
    let red = rgb(255, 110, 110);
    let one = DT_CENTER | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS;
    let row = |top: f32, bottom: f32| RECT { left: px(20.0), top: px(top), right: w - px(20.0), bottom: px(bottom) };

    // Este painel só é desenhado em dois casos: configuração, ou aviso opcional no topo.
    if v.mode == Mode::Locked {
        let line = format!("PC bloqueado  ·  {}", message.trim());
        text(mem, f.body, white, RECT { left: px(12.0), top: edge, right: w - px(12.0), bottom: h }, &line, one);
    } else {
        // Mostra os atalhos capturados até agora (ex.: "Alt + Tab   ⊞ Win   F5").
        let preview = if v.tokens.is_empty() {
            "—".to_string()
        } else {
            let start = v.tokens.len().saturating_sub(6);
            let mut p = v.tokens[start..].iter().map(token_label).collect::<Vec<_>>().join("   ");
            if start > 0 {
                p = format!("…   {p}");
            }
            p
        };
        let (title, l1, l2, hint): (&str, &str, &str, &str) = match v.mode {
            Mode::SetupSeq1 => (
                "Configurar Trava PC  (1/2)",
                "Faça a sequência secreta de atalhos que vai destravar o PC.",
                "Use atalhos comuns: Alt+Tab, tecla ⊞, F5, setas… Enter confirma.",
                "Esc cancela  ·  Backspace apaga o último  ·  mínimo 3 atalhos",
            ),
            Mode::SetupSeq2 => (
                "Configurar Trava PC  (2/2)",
                "Repita a mesma sequência para confirmar",
                "e pressione Enter.",
                "Esc cancela  ·  Backspace apaga o último",
            ),
            Mode::SetupDone | Mode::Locked => (
                "Pronto!",
                "Quando quiser sair da mesa, abra o Trava PC.",
                "Para destravar, repita a sequência de atalhos — sem clicar em nada.",
                "Fechando…",
            ),
        };
        text(mem, f.title, white, row(24.0, 62.0), title, one);
        text(mem, f.body, gray, row(78.0, 106.0), l1, one);
        text(mem, f.body, gray, row(108.0, 136.0), l2, one);
        if matches!(v.mode, Mode::SetupSeq1 | Mode::SetupSeq2) {
            text(mem, f.title, white, row(146.0, 186.0), &preview, one);
        }
        text(mem, f.small, red, row(192.0, 216.0), &v.msg, one);
        text(mem, f.small, gray, row(222.0, 248.0), hint, one);
    }

    let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
    for fo in [f.title, f.body, f.small] {
        let _ = DeleteObject(fo.into());
    }
    SelectObject(mem, old_bmp);
    let _ = DeleteObject(bmp.into());
    let _ = DeleteDC(mem);
    let _ = EndPaint(hwnd, &ps);
}

