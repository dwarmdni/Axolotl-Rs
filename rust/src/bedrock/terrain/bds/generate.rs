//! A generation job owns its child and disposable directory. Only a validated,
//! complete export is renamed into the world. No original BDS world is opened.
use super::{convert, digest, Chunk, Coords, Manifest, FORMAT};
use anyhow::{bail, ensure, Context, Result};
use flate2::{write::ZlibEncoder, Compression};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc, Arc,
    },
    thread,
    time::{Duration, Instant},
};

pub(crate) struct Generator {
    pub root: PathBuf,
    pub install: PathBuf,
    pub running: Arc<AtomicBool>,
}

struct Server<'a> {
    child: Child,
    lines: mpsc::Receiver<String>,
    running: &'a AtomicBool,
}
impl Drop for Server<'_> {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Server<'_> {
    fn command(&mut self, cmd: &str) -> Result<()> {
        writeln!(
            self.child.stdin.as_mut().context("closed BDS input")?,
            "{cmd}"
        )?;
        Ok(())
    }
    fn expect(&self, text: &str) -> Result<()> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            ensure!(
                self.running.load(Ordering::Relaxed),
                "BDS generation cancelled"
            );
            ensure!(Instant::now() < deadline, "BDS timeout waiting for {text}");
            match self.lines.recv_timeout(Duration::from_millis(100)) {
                Ok(line) if line.contains(" ERROR]") => bail!("BDS error: {line}"),
                Ok(line) if line.ends_with(text) => return Ok(()),
                Ok(_) | Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(_) => bail!("BDS exited while waiting for {text}"),
            }
        }
    }
}

impl Generator {
    fn start(&self, work: &Path, seed: i64) -> Result<Server<'_>> {
        #[cfg(unix)]
        for name in [
            "bedrock_server",
            "behavior_packs",
            "resource_packs",
            "definitions",
            "data",
        ] {
            std::os::unix::fs::symlink(self.install.join(name), work.join(name))?;
        }
        let port = TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let properties = format!(
            "level-name=source\n\
             level-seed={seed}\n\
             allow-cheats=true\n\
             online-mode=false\n\
             allow-list=false\n\
             enable-lan-visibility=false\n\
             server-ip=127.0.0.1\n\
             server-port={port}\n\
             max-players=0\n"
        );
        fs::write(work.join("server.properties"), properties)?;
        fs::write(work.join("permissions.json"), "[]")?;
        fs::write(work.join("allowlist.json"), "[]")?;
        let (tx, lines) = mpsc::channel();
        let mut server = Server {
            child: Command::new(work.join("bedrock_server").canonicalize()?)
                .current_dir(work)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .context("starting BDS")?,
            lines,
            running: &self.running,
        };
        let stdout = server.child.stdout.take().unwrap();
        thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        server.expect("Version: 1.26.70.3")?;
        server.expect("Server started.")?;
        Ok(server)
    }

    pub fn generate(&self, path: &Path, seed: i64, center: Option<Coords>) -> Result<()> {
        ensure!(
            self.running.load(Ordering::Relaxed),
            "BDS generation cancelled"
        );
        ensure!(
            !path.try_exists()?,
            "refusing to overwrite {}",
            path.display()
        );
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let work = tempfile::Builder::new()
            .prefix(".bds-")
            .tempdir_in(parent)?;
        let source = work.path().join("worlds/source");
        eprintln!("[BDS] Generating {} with seed {seed}", path.display());
        let mut server = self.start(work.path(), seed)?;
        let spawn = convert::metadata(&source, seed)?;
        let (cx, cz) = center.unwrap_or((spawn[0] >> 4, spawn[1] >> 4));
        let (x, z) = ((cx - 4) * 16, (cz - 4) * 16);
        server.command(&format!(
            "tickingarea add {x} 0 {z} {} 0 {} ax true",
            x + 143,
            z + 143
        ))?;
        server.expect("1/10 ticking areas in use.")?;
        for _ in 0..120 {
            ensure!(
                self.running.load(Ordering::Relaxed),
                "BDS generation cancelled"
            );
            thread::sleep(Duration::from_millis(100));
        }
        // BDS may discard pristine chunks. Touch only air in the sky and
        // restore each row immediately. Fail closed if a row was not empty.
        for row in (z..=z + 128).step_by(16) {
            for (new, old) in [("barrier", "air"), ("air", "barrier")] {
                server.command(&format!(
                    "fill {x} 319 {row} {} 319 {row} {new} replace {old}",
                    x + 128
                ))?;
                server.expect("129 blocks filled")?;
            }
        }
        server.command("tickingarea remove ax")?;
        server.expect("0/10 ticking areas in use.")?;
        server.command("stop")?;
        server.expect("Quit correctly")?;
        ensure!(server.child.wait()?.success(), "BDS did not stop cleanly");
        drop(server);
        let mut db = convert::open(&source)?;
        let out = work.path().join("export");
        fs::create_dir(&out)?;
        let mut manifest = Manifest {
            format: FORMAT.to_owned(),
            seed,
            spawn,
            radius: 4,
            center,
            files: Default::default(),
        };
        for i in cx - 4..=cx + 4 {
            for j in cz - 4..=cz + 4 {
                ensure!(
                    self.running.load(Ordering::Relaxed),
                    "BDS generation cancelled"
                );
                let raw = convert::chunk(&mut db, (i, j))
                    .with_context(|| format!("BDS chunk {i},{j}"))?;
                let chunk = Chunk::parse((i, j), &raw)?;
                ensure!(
                    chunk.get([i * 16, 319, j * 16]) == super::AIR,
                    "temporary block still present"
                );
                let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
                encoder.write_all(&raw)?;
                let data = encoder.finish()?;
                let name = format!("{i}.{j}.z");
                fs::write(out.join(&name), &data)?;
                manifest.files.insert(name, digest(&data));
            }
        }
        fs::write(out.join("manifest.json"), serde_json::to_vec(&manifest)?)?;
        fs::rename(out, path)?;
        eprintln!("[BDS] Published 81 chunks around {cx},{cz}");
        Ok(())
    }
}
