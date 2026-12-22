use windows::Win32::Security::Cryptography::*;

pub const ITERATIONS: u32 = 300_000;

pub fn derive(password: &str, salt: &[u8], iters: u32) -> [u8; 32] {
    let mut out = [0u8; 32];
    unsafe {
        let mut alg = BCRYPT_ALG_HANDLE::default();
        BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, BCRYPT_ALG_HANDLE_HMAC_FLAG)
            .ok()
            .expect("BCryptOpenAlgorithmProvider");
        BCryptDeriveKeyPBKDF2(alg, Some(password.as_bytes()), Some(salt), iters as u64, &mut out, 0)
            .ok()
            .expect("BCryptDeriveKeyPBKDF2");
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
    }
    out
}

pub fn random_salt() -> Vec<u8> {
    let mut salt = vec![0u8; 16];
    unsafe {
        BCryptGenRandom(None, &mut salt, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
            .ok()
            .expect("BCryptGenRandom");
    }
    salt
}

pub fn verify(password: &str, salt: &[u8], iters: u32, expected: &[u8]) -> bool {
    let got = derive(password, salt, iters);
    got.len() == expected.len() && got.iter().zip(expected).fold(0u8, |acc, (a, b)| acc | (a ^ b)) == 0
}
