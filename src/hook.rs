use crate::state::{self, Mode, Shared, Token, KEY_SOLO, M_ALT, M_CTRL, M_SHIFT, M_WIN};
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_APP_REDRAW: u32 = WM_APP + 1;
pub const WM_APP_CHECK: u32 = WM_APP + 2;
pub const WM_APP_SAVE: u32 = WM_APP + 3;
pub const WM_APP_CANCEL: u32 = WM_APP + 4;

pub static PANEL: AtomicIsize = AtomicIsize::new(0);
static BLOCK_MOUSE: AtomicBool = AtomicBool::new(false);

const MAX_SEQ: usize = 64;
pub const MIN_SEQ: usize = 3;

enum Action {
    None,
    Redraw,
    Check,
    Save,
    Cancel,
}

fn post(a: Action) {
    let msg = match a {
        Action::None => return,
        Action::Redraw => WM_APP_REDRAW,
        Action::Check => WM_APP_CHECK,
        Action::Save => WM_APP_SAVE,
        Action::Cancel => WM_APP_CANCEL,
    };
    let h = PANEL.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(0), LPARAM(0));
        }
    }
}

fn mod_bit(vk: u32) -> Option<u8> {
    match VIRTUAL_KEY(vk as u16) {
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => Some(M_CTRL),
        VK_LMENU | VK_RMENU | VK_MENU => Some(M_ALT),
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => Some(M_SHIFT),
        VK_LWIN | VK_RWIN => Some(M_WIN),
        _ => None,
    }
}

/// Guarda um atalho na janela deslizante (modo bloqueado) e pede verificação
/// quando a janela está cheia. Nada visível.
fn feed_locked(s: &mut Shared, tok: Token) -> Action {
    let n = s.seq_len;
    if n == 0 {
        return Action::None;
    }
    s.buf.push(tok);
    while s.buf.len() > n {
        s.buf[0] = Token::default();
        s.buf.remove(0);
    }
    if s.buf.len() == n {
        Action::Check
    } else {
        Action::None
    }
}

/// Acrescenta um atalho à sequência em construção (modo configuração).
fn push_setup(s: &mut Shared, tok: Token) -> Action {
    if s.buf.len() >= MAX_SEQ {
        return Action::None;
    }
    s.buf.push(tok);
    s.msg.clear();
    Action::Redraw
}

/// Processa a tecla principal de um atalho (não-modificadora) conforme o modo.
fn on_main_key(s: &mut Shared, vk: u32) -> Action {
    let esc = vk == VK_ESCAPE.0 as u32 && s.mods == 0;
    let enter = vk == VK_RETURN.0 as u32 && s.mods == 0;
    let back = vk == VK_BACK.0 as u32 && s.mods == 0;
    let tok = Token { mods: s.mods, key: (vk & 0xff) as u16 };

    match s.mode {
        Mode::Locked => feed_locked(s, tok),
        Mode::SetupSeq1 => {
            if esc {
                Action::Cancel
            } else if enter {
                if s.buf.len() < MIN_SEQ {
                    s.msg = format!("Use pelo menos {MIN_SEQ} atalhos na sequência");
                    Action::Redraw
                } else {
                    s.seq1 = std::mem::take(&mut s.buf);
                    s.mode = Mode::SetupSeq2;
                    s.msg.clear();
                    Action::Redraw
                }
            } else if back {
                s.buf.pop();
                Action::Redraw
            } else {
                push_setup(s, tok)
            }
        }
        Mode::SetupSeq2 => {
            if esc {
                Action::Cancel
            } else if enter {
                if s.buf == s.seq1 {
                    s.mode = Mode::SetupDone;
                    Action::Save
                } else {
                    s.clear_buf();
                    s.clear_seq1();
                    s.mode = Mode::SetupSeq1;
                    s.msg = "As sequências não conferem. Faça de novo.".into();
                    Action::Redraw
                }
            } else if back {
                s.buf.pop();
                Action::Redraw
            } else {
                push_setup(s, tok)
            }
        }
        Mode::SetupDone => Action::None,
    }
}

/// Emite o atalho de uma modificadora tocada sozinha (ex.: só a tecla ⊞ Windows).
fn on_solo_mod(s: &mut Shared, bit: u8) -> Action {
    let tok = Token { mods: 0, key: KEY_SOLO | bit as u16 };
    match s.mode {
        Mode::Locked => feed_locked(s, tok),
        Mode::SetupSeq1 | Mode::SetupSeq2 => push_setup(s, tok),
        Mode::SetupDone => Action::None,
    }
}

fn on_key(s: &mut Shared, vk: u32, down: bool) -> (bool, Action) {
    let idx = (vk & 0xff) as usize;
    // Travado, deixamos passar atalhos de navegação/mídia (parece um PC normal), mas
    // tudo que digita texto e todos os cliques continuam bloqueados. Na configuração,
    // engolimos tudo para capturar Alt+Tab, ⊞ etc. sem acionar de verdade.
    let pass = s.mode == Mode::Locked && locked_pass(vk);

    if !down {
        if !s.seen_down[idx] {
            // Key-up de uma tecla que já estava pressionada antes de travarmos: deixa passar.
            return (true, Action::None);
        }
        s.seen_down[idx] = false;
        if let Some(bit) = mod_bit(vk) {
            let was_solo = s.solo_vk == Some(vk) && !s.chord_used;
            s.mods &= !bit;
            s.solo_vk = None;
            if s.mods == 0 {
                s.chord_used = false;
            }
            if was_solo {
                s.last_input = Instant::now();
                return (pass, on_solo_mod(s, bit));
            }
        }
        return (pass, Action::None);
    }

    // down
    if s.seen_down[idx] {
        // Autorrepetição: não realimenta a sequência, mas respeita o passthrough.
        return (pass, Action::None);
    }
    s.seen_down[idx] = true;

    if let Some(bit) = mod_bit(vk) {
        if s.mods == 0 {
            s.solo_vk = Some(vk);
            s.chord_used = false;
        } else {
            s.chord_used = true;
            s.solo_vk = None;
        }
        s.mods |= bit;
        return (pass, Action::None);
    }

    s.chord_used = true;
    s.solo_vk = None;
    s.last_input = Instant::now();
    (pass, on_main_key(s, vk))
}

/// Teclas que continuam funcionando com o PC travado: modificadoras (p/ Alt+Tab, ⊞ Windows
/// e afins), Tab, e teclas de volume/mídia. Nenhuma delas digita texto. Letras, números,
/// Enter, Esc, F1-F12 e cliques continuam bloqueados — então ninguém escreve nem envia nada.
fn locked_pass(vk: u32) -> bool {
    if mod_bit(vk).is_some() {
        return true;
    }
    matches!(
        VIRTUAL_KEY((vk & 0xff) as u16),
        VK_TAB | VK_VOLUME_MUTE
            | VK_VOLUME_DOWN
            | VK_VOLUME_UP
            | VK_MEDIA_NEXT_TRACK
            | VK_MEDIA_PREV_TRACK
            | VK_MEDIA_PLAY_PAUSE
            | VK_MEDIA_STOP
    )
}

unsafe extern "system" fn kb_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code < 0 {
        return CallNextHookEx(None, code, wp, lp);
    }
    let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
    let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let (pass, action) = state::with(|s| on_key(s, k.vkCode, down));
    post(action);
    if pass {
        CallNextHookEx(None, code, wp, lp)
    } else {
        LRESULT(1)
    }
}

unsafe extern "system" fn mouse_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // Deixa o cursor se mover (WM_MOUSEMOVE passa); descarta cliques, rolagem e arrastar.
    if code >= 0 && BLOCK_MOUSE.load(Ordering::Relaxed) && wp.0 as u32 != WM_MOUSEMOVE {
        return LRESULT(1);
    }
    CallNextHookEx(None, code, wp, lp)
}

pub fn start(block_mouse: bool) {
    BLOCK_MOUSE.store(block_mouse, Ordering::Relaxed);
    let (tx, rx) = std::sync::mpsc::channel::<bool>();
    std::thread::spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let hmod: HINSTANCE = GetModuleHandleW(None).unwrap_or_default().into();
        let install = |id: WINDOWS_HOOK_ID, f: HOOKPROC| SetWindowsHookExW(id, f, Some(hmod), 0).ok();

        let mut kb = install(WH_KEYBOARD_LL, Some(kb_proc));
        let mut ms = if block_mouse { install(WH_MOUSE_LL, Some(mouse_proc)) } else { None };
        let _ = tx.send(kb.is_some() && (!block_mouse || ms.is_some()));

        SetTimer(None, 0, 3000, None);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_TIMER {
                if let Some(n) = install(WH_KEYBOARD_LL, Some(kb_proc)) {
                    if let Some(old) = kb.replace(n) {
                        let _ = UnhookWindowsHookEx(old);
                    }
                }
                if block_mouse {
                    if let Some(n) = install(WH_MOUSE_LL, Some(mouse_proc)) {
                        if let Some(old) = ms.replace(n) {
                            let _ = UnhookWindowsHookEx(old);
                        }
                    }
                }
                continue;
            }
            DispatchMessageW(&msg);
        }
    });
    if !rx.recv().unwrap_or(false) {
        crate::fatal("Não foi possível instalar os hooks de teclado/mouse.");
    }
}
