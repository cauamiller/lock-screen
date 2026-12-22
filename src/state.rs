use std::sync::Mutex;
use std::time::Instant;

pub const M_CTRL: u8 = 1;
pub const M_ALT: u8 = 2;
pub const M_SHIFT: u8 = 4;
pub const M_WIN: u8 = 8;

/// Marca de uma tecla modificadora tocada sozinha (ex.: só a tecla ⊞ Windows, ou só Alt).
/// O bit (M_CTRL/M_ALT/M_SHIFT/M_WIN) vai nos 4 bits baixos.
pub const KEY_SOLO: u16 = 0xF000;

/// Um "passo" da sequência de desbloqueio: um atalho.
/// - tecla normal (A, Tab, F5, seta...) possivelmente com modificadores segurados;
/// - ou uma modificadora tocada sozinha (key = KEY_SOLO | bit, mods = 0).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Token {
    pub mods: u8,
    pub key: u16,
}

/// Serialização canônica e determinística da sequência, usada só como entrada do hash.
pub fn seq_to_string(seq: &[Token]) -> String {
    let mut s = String::new();
    for t in seq {
        if !s.is_empty() {
            s.push('-');
        }
        s.push_str(&format!("{}.{}", t.mods, t.key));
    }
    s
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Locked,
    SetupSeq1,
    SetupSeq2,
    SetupDone,
}

impl Mode {
    pub fn is_setup(self) -> bool {
        matches!(self, Mode::SetupSeq1 | Mode::SetupSeq2 | Mode::SetupDone)
    }
}

pub struct Shared {
    pub mode: Mode,
    /// No modo bloqueado é uma janela deslizante com os últimos atalhos capturados.
    pub buf: Vec<Token>,
    pub seq1: Vec<Token>,
    pub seq_len: usize,
    pub mods: u8,
    /// vk bruto de uma modificadora candidata a "tocada sozinha", enquanto segurada.
    pub solo_vk: Option<u32>,
    /// true quando a combinação atual deixou de ser um toque solo (virou acorde).
    pub chord_used: bool,
    pub seen_down: [bool; 256],
    pub msg: String,
    pub last_input: Instant,
}

impl Shared {
    pub fn new(mode: Mode, seq_len: usize) -> Self {
        Shared {
            mode,
            buf: Vec::new(),
            seq1: Vec::new(),
            seq_len,
            mods: 0,
            solo_vk: None,
            chord_used: false,
            seen_down: [false; 256],
            msg: String::new(),
            last_input: Instant::now(),
        }
    }

    pub fn clear_buf(&mut self) {
        self.buf.iter_mut().for_each(|t| *t = Token::default());
        self.buf.clear();
    }

    pub fn clear_seq1(&mut self) {
        self.seq1.iter_mut().for_each(|t| *t = Token::default());
        self.seq1.clear();
    }
}

static SHARED: Mutex<Option<Shared>> = Mutex::new(None);

pub fn init(s: Shared) {
    *SHARED.lock().unwrap_or_else(|e| e.into_inner()) = Some(s);
}

pub fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    f(g.as_mut().expect("estado não inicializado"))
}
