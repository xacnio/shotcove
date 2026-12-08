use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

fn main() {
    embed_credentials();
    #[cfg(windows)]
    embed_icon();
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        // screencapturekit links the Swift runtime without an rpath to it.
        println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
    }
}

#[cfg(windows)]
fn embed_icon() {
    let root = std::path::PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let icon = root.join("assets/app/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let icon = icon.to_string_lossy().replace('\\', "/");
    let resources = Path::new(&env::var_os("OUT_DIR").unwrap()).join("shotcove.rc");
    fs::write(&resources, format!("1 ICON \"{icon}\"\n")).expect("write Shotcove resources");
    embed_resource::compile(resources, embed_resource::NONE)
        .manifest_optional()
        .expect("embed Shotcove icon");
}

/// Embeds the Google OAuth client from `.env` or the environment, XOR-obfuscated.
fn embed_credentials() {
    let root = env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let env_file = Path::new(&root).join(".env");
    if env_file.exists() {
        load_env_file(&env_file);
        println!("cargo:rerun-if-changed={}", env_file.display());
    }
    println!("cargo:rerun-if-env-changed=GOOGLE_CLIENT_ID");
    println!("cargo:rerun-if-env-changed=GOOGLE_CLIENT_SECRET");

    let client_id = env::var("GOOGLE_CLIENT_ID").unwrap_or_default();
    let client_secret = env::var("GOOGLE_CLIENT_SECRET").unwrap_or_default();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos();
    let key = random_key(nanos);
    let content = format!(
        "pub(super) const _CRED_KEY: &[u8] = &{key:?};\n\
         pub(super) const _ENC_CLIENT_ID: &[u8] = &{:?};\n\
         pub(super) const _ENC_CLIENT_SECRET: &[u8] = &{:?};\n",
        xor(client_id.as_bytes(), &key),
        xor(client_secret.as_bytes(), &key),
    );
    let out = env::var("OUT_DIR").unwrap();
    fs::write(format!("{out}/credentials.rs"), content).expect("write credentials.rs");
}

/// Variables already set in the environment take precedence over the file.
fn load_env_file(path: &Path) {
    let Ok(file) = fs::File::open(path) else {
        return;
    };
    for line in BufReader::new(file).lines().map_while(Result::ok) {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            if env::var(key.trim()).is_err() {
                env::set_var(key.trim(), value.trim().trim_matches(['"', '\'']));
            }
        }
    }
}

/// 32 pseudo-random bytes from a linear congruential generator.
fn random_key(seed: u32) -> Vec<u8> {
    let mut state = u64::from(seed) ^ 0x517cc1b727220a95;
    (0..32)
        .map(|_| {
            state = state
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((state >> 33) ^ state) as u8
        })
        .collect()
}

fn xor(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .zip(key.iter().cycle())
        .map(|(byte, key)| byte ^ key)
        .collect()
}
