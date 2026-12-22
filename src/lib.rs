mod arc;
mod catalog;
mod library;
mod mtp;
use anyhow::{Context, Result, bail, ensure};
use clap::Parser;
use library::*;
use std::{
    fs,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::*;

#[derive(Clone, Default, Parser, PartialEq, Eq)]
#[command(about = "Sincroniza ultimate/mods. Simula salvo que se indique --apply.")]
pub struct Options {
    #[arg(long, default_value = "")]
    pub sd: String,
    #[arg(long, default_value = "")]
    pub label: String,
    #[arg(long, default_value = "")]
    pub source: String,
    #[arg(long, default_value = "")]
    pub backup_dir: String,
    #[arg(long, conflicts_with = "dry_run")]
    pub apply: bool,
    #[arg(long)]
    pub dry_run: bool,
    #[arg(long)]
    pub mtp: bool,
    #[arg(long,conflicts_with_all=["apply","mtp"])]
    pub compare: Option<PathBuf>,
    #[arg(long)]
    pub detect: bool,
    #[arg(long, requires = "mtp")]
    pub quick: bool,
    #[arg(long, requires = "apply")]
    pub no_backup: bool,
    #[arg(long, requires = "apply")]
    pub enable_new: bool,
}
fn wide(p: &Path) -> Vec<u16> {
    p.as_os_str().encode_wide().chain([0]).collect()
}
fn decode(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|x| *x == 0).unwrap_or(s.len())])
}
fn volume(root: &Path) -> Result<(String, String, String)> {
    let p = wide(root);
    let (mut id, mut label, mut kind) = ([0; 261], [0; 261], [0; 40]);
    unsafe {
        if GetVolumeNameForVolumeMountPointW(p.as_ptr(), id.as_mut_ptr(), 261) == 0
            || GetVolumeInformationW(
                p.as_ptr(),
                label.as_mut_ptr(),
                261,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                kind.as_mut_ptr(),
                40,
            ) == 0
        {
            return Err(std::io::Error::last_os_error())
                .with_context(|| format!("No se pudo leer {}", root.display()));
        }
    }
    Ok((decode(&id), decode(&label), decode(&kind)))
}
fn space(free: u64, need: u64) -> Result<()> {
    ensure!(
        free > need.saturating_add(64 << 20),
        "Espacio insuficiente. Se requieren {} MiB más 64 MiB de margen",
        need >> 20
    );
    Ok(())
}
fn check_space(p: &Path, n: u64) -> Result<()> {
    let mut free = 0;
    if unsafe {
        GetDiskFreeSpaceExW(
            wide(p).as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(std::io::Error::last_os_error().into());
    }
    space(free, n)
}
fn fat(t: &Tree) -> Result<()> {
    ensure!(
        t.values().flatten().all(|v| v.0 < 1 << 32),
        "Archivo demasiado grande para FAT32"
    );
    Ok(())
}
fn drive(input: &str) -> Result<PathBuf> {
    let s = input.strip_suffix(['\\', '/']).unwrap_or(input);
    ensure!(
        s.len() == 2 && s.ends_with(':') && s.as_bytes()[0].is_ascii_alphabetic(),
        "Usa una letra como S:"
    );
    Ok(format!("{}\\", s.to_ascii_uppercase()).into())
}
pub use mtp::detect_mtp;
pub fn detect_card(label: &str, log: Log) -> Option<String> {
    let mut cards = vec![];
    for c in 'A'..='Z' {
        let root = drive(&format!("{c}:")).unwrap();
        if root.join("ultimate/mods").is_dir()
            && let Ok((_, name, kind)) = volume(&root)
        {
            log(format!("SD · {c}:  {name}  {kind}"));
            if label.eq_ignore_ascii_case(&name) {
                cards.push(format!("{c}:"));
            }
        }
    }
    if cards.is_empty() {
        log(format!("Sin unidad {label} con ultimate/mods"));
    }
    (cards.len() == 1).then(|| cards.remove(0))
}
pub fn detect(label: &str, log: Log) -> (Option<String>, bool) {
    let card = detect_card(label, log);
    let mtp = match detect_mtp(log, None) {
        Ok(_) => true,
        Err(e) => {
            log(format!("{e:#}"));
            false
        }
    };
    (card, mtp)
}
#[derive(PartialEq, Eq)]
pub struct Preview {
    local: Index,
    identity: String,
    pc: Tree,
    sd: Tree,
    resume: Option<String>,
}
impl Preview {
    pub fn additions(&self) -> Names {
        mods(&self.pc)
            .difference(&mods(&self.sd))
            .cloned()
            .collect()
    }
    pub fn resumed(&self) -> bool {
        self.resume.is_some()
    }
}
fn resume_tree(o: &Options, id: &str, job: &str, log: Log) -> Result<Tree> {
    if catalog::journal(o, id)?.join(job).is_dir() {
        log("Leyendo plan local sin respaldo externo".into());
        catalog::pending_tree(o, id, job)
    } else {
        ensure!(
            !o.backup_dir.is_empty(),
            "Selecciona la carpeta del respaldo"
        );
        scan(
            &Path::new(&o.backup_dir).join(job),
            "Verificando respaldo",
            log,
        )
    }
}
pub fn recover(o: &Options, log: Log) -> Result<Option<Preview>> {
    ensure!(o.mtp && !o.apply, "Selecciona MTP para recuperar el plan");
    let r = mtp::Remote::open(log)?;
    let mut dirs = vec![catalog::journal(o, &r.identity)?];
    if !o.backup_dir.is_empty() {
        dirs.push(clean_path(Path::new(&o.backup_dir))?);
    }
    let job = r.pending(&dirs)?;
    log(format!("Recuperando plan desde {job}"));
    let sd = resume_tree(o, &r.identity, &job, log)?;
    let (pc, local) = snapshot(Path::new(&o.source), "Leyendo MOSAIC", log)?;
    log(format!(
        "{} mods · {} archivos · {} MiB",
        mods(&pc).len(),
        pc.values().flatten().count(),
        bytes(&pc) >> 20
    ));
    let p = plan(&pc, &sd, log)?;
    ensure!(
        !p.remove.is_empty() || !p.write.is_empty(),
        "El respaldo y el origen ya coinciden"
    );
    log("Plan recuperado. Se verificarán los mods afectados antes de cambiarlos.".into());
    Ok(Some(Preview {
        local,
        identity: r.identity,
        pc,
        sd,
        resume: Some(job),
    }))
}
fn separate(a: &Path, b: &Path) -> Result<()> {
    let x = fs::canonicalize(a)?.to_string_lossy().to_uppercase();
    let y = fs::canonicalize(b)?.to_string_lossy().to_uppercase();
    ensure!(
        !Path::new(&x).starts_with(&y) && !Path::new(&y).starts_with(&x),
        "Rutas superpuestas: {x} y {y}"
    );
    Ok(())
}
fn changed(pc: &Tree, p: &Plan) -> Tree {
    pc.iter()
        .filter(|(k, _)| p.write.contains(base(k)))
        .map(|(k, v)| (k.clone(), *v))
        .collect()
}
fn direct(
    root: &Path,
    src: &Path,
    preview: &Preview,
    plan: &Plan,
    job: &str,
    guard: &dyn Fn() -> Result<()>,
    log: Log,
) -> Result<()> {
    guard()?;
    let active = root.join("ultimate/mods");
    let sector = clean_path(&root.join("backup"))?;
    fs::create_dir_all(&sector)?;
    let work = sector.join(job);
    fs::create_dir(&work)?;
    let stage = work.join("mods-pendientes");
    let old = work.join("mods-anteriores");
    fs::create_dir(&stage)?;
    fs::create_dir(&old)?;
    let subset = changed(&preview.pc, plan);
    log(format!("Preparando cambios en {}", work.display()));
    copy(src, &stage, &subset, log)?;
    ensure!(
        scan(&stage, "Verificando cambios", log)? == subset
            && index(src)? == preview.local
            && scan(&active, "Revisando tarjeta", log)? == preview.sd,
        "La biblioteca cambió antes de activar"
    );
    let moves: Vec<_> = plan
        .remove
        .iter()
        .map(|k| (active.join(k), old.join(k)))
        .chain(plan.write.iter().map(|k| (stage.join(k), active.join(k))))
        .collect();
    log("Activando cambios en la tarjeta".into());
    activate(
        &moves,
        |a, b| {
            guard()?;
            clean_path(a)?;
            clean_path(b)?;
            ensure!(!b.try_exists()?, "Destino ocupado: {}", b.display());
            fs::rename(a, b)?;
            Ok(())
        },
        || {
            guard()?;
            ensure!(
                scan(&active, "Verificación final", log)? == preview.pc,
                "SHA-256 o estructura diferente"
            );
            Ok(())
        },
    )?;
    if !plan.remove.is_empty() {
        log(format!("Anteriores en {}", old.display()));
    }
    Ok(())
}
fn backup(
    dir: &Path,
    job: &str,
    expected: &Tree,
    fill: impl FnOnce(&Path) -> Result<()>,
    log: Log,
) -> Result<()> {
    check_space(dir, bytes(expected))?;
    let tmp = dir.join(format!(".{job}-pendiente"));
    let dest = dir.join(job);
    ensure!(!dest.try_exists()?, "Ya existe el respaldo");
    fs::create_dir(&tmp)?;
    log(format!("Respaldando en {}", tmp.display()));
    fill(&tmp)?;
    ensure!(
        scan(&tmp, "Verificando respaldo externo", log)? == *expected,
        "Respaldo diferente de la biblioteca original"
    );
    fs::rename(tmp, &dest)?;
    log(format!("Respaldo verificado · {}", dest.display()));
    Ok(())
}
pub fn seed(o: &Options, log: Log) -> Result<()> {
    ensure!(o.mtp && !o.apply, "Solo para una pareja MTP ya verificada");
    let r = mtp::Remote::open(log)?;
    let pc = scan(Path::new(&o.source), "Leyendo MOSAIC", log)?;
    ensure!(
        !mods(&pc).is_empty() && r.names()? == mods(&pc),
        "Las carpetas no coinciden. Usa Verificar todo"
    );
    catalog::save(o, &r.identity, &pc, log)?;
    log(
        "Referencia importada de la PC. Se cotejaron solo los nombres de las carpetas del Switch."
            .into(),
    );
    Ok(())
}
pub fn run(o: &Options, expected: Option<Preview>, log: Log) -> Result<Option<Preview>> {
    let src = clean_path(Path::new(&o.source))?;
    let mut card = None;
    let mut remote = None;
    let identity = if let Some(dir) = &o.compare {
        ensure!(!o.apply, "Comparación de solo lectura");
        dir.display().to_string()
    } else if o.mtp {
        let r = mtp::Remote::open(log)?;
        let id = r.identity.clone();
        remote = Some(r);
        id
    } else {
        let root = drive(&o.sd)?;
        let (id, label, kind) = volume(&root)?;
        ensure!(
            label.eq_ignore_ascii_case(&o.label),
            "Etiqueta {label}, se esperaba {}",
            o.label
        );
        log(format!("Tarjeta · {} {label} {kind}", root.display()));
        clean_path(&root.join("backup"))?;
        card = Some((root, kind));
        id
    };
    let guard = || -> Result<()> {
        if let Some((root, _)) = &card
            && volume(root)?.0 != identity
        {
            bail!("Cambió la tarjeta");
        }
        Ok(())
    };
    log(format!("Origen · {}", src.display()));
    let (pc, local) = if let Some(v) = &expected {
        ensure!(o.apply && v.identity == identity, "El dispositivo cambió");
        log("Validando fechas y tamaños locales del plan".into());
        let current = index(&src)?;
        ensure!(current == v.local, "Cambió el origen. Analiza de nuevo.");
        (v.pc.clone(), current)
    } else {
        snapshot(&src, "Leyendo MOSAIC", log)?
    };
    ensure!(!mods(&pc).is_empty(), "Biblioteca local vacía");
    log(format!(
        "{} mods · {} archivos · {} MiB",
        mods(&pc).len(),
        pc.values().flatten().count(),
        bytes(&pc) >> 20
    ));
    let resume = expected.as_ref().and_then(|v| v.resume.clone());
    let sd = if let Some(job) = &resume {
        ensure!(
            o.apply && o.mtp,
            "La recuperación requiere el destino original"
        );
        resume_tree(o, &identity, job, log)?
    } else if let Some(dir) = &o.compare {
        scan(dir, "Leyendo referencia", log)?
    } else if let Some(r) = &remote {
        if let Some(v) = &expected {
            ensure!(
                r.names()? == mods(&v.sd),
                "Cambió la lista de mods del destino"
            );
            v.sd.clone()
        } else if o.quick {
            let prev = catalog::load(o, &identity)?;
            r.quick(&pc, &prev, log)?
        } else {
            let t = r.read("mods", None, log)?;
            if let Err(e) = catalog::save(o, &identity, &t, log) {
                log(format!("No se guardó la referencia · {e}"));
            }
            t
        }
    } else {
        let (root, kind) = card.as_ref().unwrap();
        if kind.eq_ignore_ascii_case("FAT32") {
            fat(&pc)?;
        }
        separate(&src, root)?;
        scan(&root.join("ultimate/mods"), "Leyendo microSD", log)?
    };
    if resume.is_none() {
        log(format!(
            "Biblioteca activa · {} mods · {} archivos · {} MiB",
            mods(&sd).len(),
            sd.values().flatten().count(),
            bytes(&sd) >> 20
        ));
    }
    let p = plan(&pc, &sd, log)?;
    let preview = Preview {
        local,
        identity: identity.clone(),
        pc,
        sd,
        resume: resume.clone(),
    };
    if let Some(check) = expected {
        ensure!(
            check == preview,
            "Cambió el dispositivo o el contenido. Vuelve a analizar."
        );
    }
    if p.write.is_empty() && p.remove.is_empty() {
        if o.quick && o.mtp {
            catalog::save(o, &identity, &preview.sd, log)?;
        }
        log(if o.quick && o.mtp {
            "Sin cambios respecto a la referencia. Usa Verificar todo si editaste la SD por fuera."
        } else {
            "Las bibliotecas coinciden."
        }
        .into());
        return Ok(None);
    }
    let delta = changed(&preview.pc, &p);
    let n = bytes(&delta);
    log(format!(
        "Plan incremental · {} carpetas para enviar · {} archivos · {} carpetas para apartar",
        p.write.len(),
        delta.values().flatten().count(),
        p.remove.len()
    ));
    log(format!(
        "Transferencia · {} MiB    Respaldo · {} MiB",
        n >> 20,
        bytes(&preview.sd) >> 20
    ));
    if !o.apply {
        log("Simulación terminada. Sin escrituras.".into());
        return Ok(Some(preview));
    }
    guard()?;
    if let Some((root, _)) = &card {
        check_space(root, n)?;
    }
    if let Some(r) = &remote {
        r.check(&delta)?;
    }
    let job = resume.clone().unwrap_or_else(|| {
        chrono::Local::now()
            .format("MOSAIC-%Y-%m-%d_%H%M%S")
            .to_string()
    });
    if resume.is_none() && !o.no_backup {
        let backup_dir = clean_path(Path::new(&o.backup_dir))?;
        let parent = backup_dir
            .ancestors()
            .find(|p| p.exists())
            .context("No existe la unidad de respaldo")?;
        if let Some((root, _)) = &card {
            separate(root, parent)?;
        }
        ensure!(
            !Path::new(&fs::canonicalize(parent)?.to_string_lossy().to_uppercase())
                .starts_with(fs::canonicalize(&src)?.to_string_lossy().to_uppercase()),
            "Respaldo dentro del origen"
        );
        fs::create_dir_all(&backup_dir)?;
        separate(&src, &backup_dir)?;
        backup(
            &backup_dir,
            &job,
            &preview.sd,
            |tmp| {
                if let Some(r) = &remote {
                    ensure!(
                        r.read("mods", Some(tmp), log)? == preview.sd,
                        "Cambió el contenido MTP"
                    );
                } else {
                    copy(
                        &card.as_ref().unwrap().0.join("ultimate/mods"),
                        tmp,
                        &preview.sd,
                        log,
                    )?;
                }
                Ok(())
            },
            log,
        )?;
    } else if resume.is_none() {
        if remote.is_some() {
            catalog::record(o, &identity, &job, &preview.sd)?;
        }
        log("Sin copia externa. Los mods sustituidos se apartarán en la tarjeta.".into());
    } else {
        log(format!("Reanudando {job}"));
    }
    if let Some(r) = &remote {
        if let Err(e) = r.apply(&src, &preview, &p, &delta, &job, log) {
            // A move may have succeeded even when WPD cannot reopen the new path.
            // Make the next quick scan read every affected folder on the device.
            let mut keep = mods(&preview.sd);
            keep.retain(|name| !p.remove.contains(name) && !p.write.contains(name));
            if let Err(problem) =
                catalog::save(o, &identity, &catalog::subset(&preview.sd, &keep), log)
            {
                log(format!(
                    "Referencia no actualizada. Usa Verificar todo · {problem}"
                ));
            }
            return Err(e);
        }
        if let Err(e) = catalog::save(o, &identity, &preview.pc, log) {
            log(format!("No se guardó la referencia · {e}"));
        }
        log(format!(
            "Biblioteca activa · {} mods · {} archivos · {} MiB",
            mods(&preview.pc).len(),
            preview.pc.values().flatten().count(),
            bytes(&preview.pc) >> 20
        ));
        log("Cambios verificados con SHA-256. Se conservaron las demás carpetas.".into());
        arc::finish(o, &preview, || r.profile_root(), log);
        return Ok(None);
    } else {
        direct(
            &card.as_ref().unwrap().0,
            &src,
            &preview,
            &p,
            &job,
            &guard,
            log,
        )?;
    }
    log(format!(
        "Biblioteca activa · {} mods · {} archivos · {} MiB",
        mods(&preview.pc).len(),
        preview.pc.values().flatten().count(),
        bytes(&preview.pc) >> 20
    ));
    log("Sincronización verificada con SHA-256.".into());
    arc::finish(
        o,
        &preview,
        || {
            guard()?;
            clean_path(&card.as_ref().unwrap().0.join("ultimate/arcropolis/config"))
        },
        log,
    );
    Ok(None)
}

#[cfg(test)]
mod tests;
