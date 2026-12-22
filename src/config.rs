use std::path::PathBuf;

pub struct Config {
    pub seq_len: usize,
    pub salt: Vec<u8>,
    pub hash: Vec<u8>,
    pub iters: u32,
    pub opacity: u8,
    pub message: String,
}

pub fn path() -> PathBuf {
    if let Some(p) = std::env::var_os("TRAVA_PC_CONFIG") {
        return PathBuf::from(p);
    }
    let base = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    base.join("TravaPC").join("config.ini")
}

pub fn load() -> Option<Config> {
    let text = std::fs::read_to_string(path()).ok()?;
    let mut c = Config {
        seq_len: 0,
        salt: Vec::new(),
        hash: Vec::new(),
        iters: 0,
        opacity: 1,
        message: String::new(),
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let v = v.trim();
        match k.trim() {
            "tamanho_sequencia" => c.seq_len = v.parse().ok()?,
            "salt" => c.salt = from_hex(v)?,
            "hash" => c.hash = from_hex(v)?,
            "iteracoes" => c.iters = v.parse().ok()?,
            "opacidade" => c.opacity = v.parse().unwrap_or(1),
            "mensagem" => c.message = v.to_string(),
            _ => {}
        }
    }
    if c.seq_len == 0 || c.salt.is_empty() || c.hash.len() != 32 || c.iters == 0 {
        return None;
    }
    Some(c)
}

pub fn save(c: &Config) -> std::io::Result<()> {
    let p = path();
    if let Some(dir) = p.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = format!(
        "# Trava PC — apague este arquivo (ou rode com --configurar) para redefinir a sequência\n\
         # A sequência de desbloqueio NÃO fica aqui: só o tamanho dela e um hash PBKDF2.\n\
         tamanho_sequencia={}\nsalt={}\nhash={}\niteracoes={}\n\
         # 0-255: quanto escurece a tela enquanto bloqueado (1 = praticamente invisível)\nopacidade={}\n\
         # vazio = modo discreto (nada na tela); com texto, mostra um aviso no topo\nmensagem={}\n",
        c.seq_len,
        to_hex(&c.salt),
        to_hex(&c.hash),
        c.iters,
        c.opacity,
        c.message,
    );
    std::fs::write(p, text)
}

fn to_hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn from_hex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok()).collect()
}
