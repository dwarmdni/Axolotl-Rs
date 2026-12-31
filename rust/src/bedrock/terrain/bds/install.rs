//! Only the managed BDS mode provisions the pinned Linux server.
//! Never execute an unverified download or overwrite an existing install.
use anyhow::{ensure, Context, Result};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

const URL: &str =
    "https://www.minecraft.net/bedrockdedicatedserver/bin-linux/bedrock-server-1.26.70.3.zip";
const ARCHIVE: &str = "495b0440c31fe2eb721fe9a3c57144456dda202e70c464fac96dc501670560fb";
const EXECUTABLE: &str = "99974bcda94f033a3b715e159a2b6b55da684a9fbe2eb9dfec1d4506f5ed46d7";

async fn download(file: &mut fs::File) -> Result<()> {
    let client = reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(600))
        .build()?;
    let mut response = client.get(URL).send().await?.error_for_status()?;
    let mut hash = openssl::sha::Sha256::new();
    let mut size = 0;
    while let Some(chunk) = response.chunk().await? {
        size += chunk.len();
        ensure!(size <= 110 * 1024 * 1024, "oversized BDS archive");
        file.write_all(&chunk)?;
        hash.update(&chunk);
    }
    let actual: String = hash.finish().iter().map(|n| format!("{n:02x}")).collect();
    ensure!(actual == ARCHIVE, "BDS archive checksum mismatch");
    Ok(())
}

pub(super) fn installation(custom: Option<&Path>, running: &AtomicBool) -> Result<PathBuf> {
    ensure!(
        cfg!(all(target_os = "linux", target_arch = "x86_64")),
        "BDS generation requires Linux x86-64"
    );
    let path = custom.unwrap_or(Path::new("bds"));
    if custom.is_none() && !path.try_exists()? {
        eprintln!("[BDS] Downloading official Linux 1.26.70.3 from {URL}");
        let temp = tempfile::tempdir_in(".")?;
        let mut file = tempfile::tempfile_in(temp.path())?;
        let cancelled = async {
            while running.load(Ordering::Relaxed) {
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        };
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?;
        runtime.block_on(async {
            tokio::select! {
                result = download(&mut file) => result,
                _ = cancelled => anyhow::bail!("BDS download cancelled"),
            }
        }).context("could not install BDS automatically, set bds-dir to an extracted 1.26.70.3 installation")?;
        let unpacked = temp.path().join("install");
        zip::ZipArchive::new(file)?.extract(&unpacked)?;
        ensure!(
            !path.try_exists()?,
            "BDS directory appeared during installation"
        );
        fs::rename(unpacked, path)?;
    }
    let install = path
        .canonicalize()
        .with_context(|| format!("missing BDS installation {}", path.display()))?;
    let exe = install.join("bedrock_server");
    let mut f = fs::File::open(&exe).with_context(|| format!("missing {}", exe.display()))?;
    let mut hash = openssl::hash::Hasher::new(openssl::hash::MessageDigest::sha256())?;
    std::io::copy(&mut f, &mut hash)?;
    let actual: String = hash.finish()?.iter().map(|n| format!("{n:02x}")).collect();
    ensure!(
        actual == EXECUTABLE,
        "unexpected bedrock_server, expected official Linux 1.26.70.3"
    );
    for dir in ["behavior_packs", "resource_packs", "definitions", "data"] {
        ensure!(install.join(dir).is_dir(), "missing BDS directory {dir}");
    }
    Ok(install)
}
