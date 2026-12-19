use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{self, Read},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

pub type Log<'a> = &'a dyn Fn(String);
pub type Tree = BTreeMap<String, Option<(u64, [u8; 32])>>;
pub type Names = BTreeSet<String>;
pub type Index = BTreeMap<String, Option<(u64, SystemTime)>>;

pub fn safe(name: &str) -> Result<()> {
    let stem = name.split('.').next().unwrap().trim().to_uppercase();
    ensure!(
        !name.is_empty()
            && !name.ends_with([' ', '.'])
            && !name
                .chars()
                .any(|c| c.is_control() || r#"\/:*?"<>|"#.contains(c))
            && !matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            )
            && !(["COM", "LPT"]
                .iter()
                .any(|p| stem
                    .strip_prefix(p)
                    .is_some_and(|s| s.chars().count() == 1 && "0123456789¹²³".contains(s)))),
        "Nombre no permitido: {name:?}"
    );
    Ok(())
}
pub fn plain(p: &Path) -> Result<fs::Metadata> {
    let m = fs::symlink_metadata(p).with_context(|| format!("Revisar {}", p.display()))?;
    ensure!(
        m.file_attributes() & 0x400 == 0,
        "Enlace o punto de montaje: {}",
        p.display()
    );
    Ok(m)
}
pub fn clean_path(p: &Path) -> Result<PathBuf> {
    ensure!(
        p.is_absolute() && !p.components().any(|x| x == std::path::Component::ParentDir),
        "Usa una ruta absoluta sin .."
    );
    for a in p.ancestors() {
        if a.try_exists()? {
            plain(a)?;
        }
    }
    Ok(p.to_owned())
}
pub fn index(root: &Path) -> Result<Index> {
    fn visit(p: &Path, prefix: &str, out: &mut Index) -> Result<()> {
        let mut seen = Names::new();
        for item in fs::read_dir(p).with_context(|| format!("Leer {}", p.display()))? {
            let entry = item?;
            let name = entry
                .file_name()
                .into_string()
                .map_err(|_| anyhow::anyhow!("Nombre Unicode inválido"))?;
            safe(&name)?;
            ensure!(seen.insert(name.to_uppercase()), "Nombre duplicado: {name}");
            let rel = format!("{prefix}{name}");
            let path = entry.path();
            let m = plain(&path)?;
            if m.is_dir() {
                out.insert(rel.clone(), None);
                visit(&path, &format!("{rel}/"), out)?;
            } else {
                ensure!(
                    m.is_file() && !prefix.is_empty(),
                    "Archivo inesperado: {}",
                    path.display()
                );
                out.insert(rel, Some((m.len(), m.modified()?)));
            }
        }
        Ok(())
    }
    clean_path(root)?;
    let mut out = Index::new();
    visit(root, "", &mut out)?;
    Ok(out)
}
pub fn digest(mut input: impl Read, size: u64) -> Result<[u8; 32]> {
    let mut hash = Sha256::new();
    ensure!(
        io::copy(&mut input, &mut hash)? == size,
        "Tamaño distinto durante la lectura"
    );
    Ok(hash.finalize().into())
}
pub fn scan(root: &Path, title: &str, log: Log) -> Result<Tree> {
    Ok(snapshot(root, title, log)?.0)
}
pub fn snapshot(root: &Path, title: &str, log: Log) -> Result<(Tree, Index)> {
    use rayon::prelude::*;
    log(title.into());
    let before = index(root)?;
    let mut out = Tree::new();
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(std::thread::available_parallelism()?.get().min(4))
        .build()?;
    let rows: Vec<_> = before.iter().collect();
    for chunk in rows.chunks(512) {
        let part: Result<Vec<_>> = pool.install(|| {
            chunk
                .par_iter()
                .map(|&(k, v)| {
                    let val = if let Some((size, _)) = v {
                        Some((
                            *size,
                            digest(
                                fs::File::open(root.join(k)).with_context(|| k.clone())?,
                                *size,
                            )?,
                        ))
                    } else {
                        None
                    };
                    Ok((k.clone(), val))
                })
                .collect()
        });
        out.extend(part?);
        log(format!("{title} · {} / {}", out.len(), before.len()));
    }
    ensure!(
        index(root)? == before,
        "Cambios durante la lectura de {}",
        root.display()
    );
    Ok((out, before))
}
pub fn copy(src: &Path, dst: &Path, tree: &Tree, log: Log) -> Result<()> {
    for (i, (k, v)) in tree.iter().enumerate() {
        let dest = dst.join(k);
        if v.is_none() {
            fs::create_dir(dest)?;
        } else {
            let from = src.join(k);
            plain(&from)?;
            ensure!(!dest.try_exists()?, "Destino ocupado: {k}");
            fs::copy(from, dest).with_context(|| format!("Copiar {k}"))?;
        }
        if i % 400 == 399 {
            log(format!("Copia · {} / {}", i + 1, tree.len()));
        }
    }
    Ok(())
}
pub fn bytes(t: &Tree) -> u64 {
    t.values().flatten().map(|x| x.0).sum()
}
pub fn mods(t: &Tree) -> Names {
    t.keys().filter(|k| !k.contains('/')).cloned().collect()
}
pub fn base(k: &str) -> &str {
    k.split('/').next().unwrap()
}
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    pub write: Names,
    pub remove: Names,
}
pub fn plan(pc: &Tree, sd: &Tree, log: Log) -> Result<Plan> {
    let a = mods(pc);
    let b = mods(sd);
    ensure!(!a.is_empty(), "Origen vacío. No se retirará ningún mod.");
    let new: Names = a.difference(&b).cloned().collect();
    let old: Names = b.difference(&a).cloned().collect();
    let mut changed = Names::new();
    for (x, y) in [(pc, sd), (sd, pc)] {
        for (k, v) in x {
            let m = base(k);
            if y.get(k) != Some(v) && a.contains(m) && b.contains(m) {
                changed.insert(m.to_owned());
            }
        }
    }
    log(format!(
        "{} nuevo{}   ·   {} modificado{}   ·   {} para retirar",
        new.len(),
        if new.len() == 1 { "" } else { "s" },
        changed.len(),
        if changed.len() == 1 { "" } else { "s" },
        old.len()
    ));
    for (label, set) in [("Nuevo", &new), ("Actualizar", &changed), ("Retirar", &old)] {
        for name in set {
            log(format!("{label}   {name}"));
        }
    }
    Ok(Plan {
        write: new.union(&changed).cloned().collect(),
        remove: old.union(&changed).cloned().collect(),
    })
}
pub fn activate<T>(
    moves: &[(T, T)],
    mut mv: impl FnMut(&T, &T) -> Result<()>,
    verify: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let mut done = 0;
    let result = (|| {
        for (a, b) in moves {
            mv(a, b)?;
            done += 1;
        }
        verify()
    })();
    if let Err(e) = result {
        for (a, b) in moves[..done].iter().rev() {
            if let Err(r) = mv(b, a) {
                bail!(
                    "Error: {e:#}. Reversión incompleta: {r:#}. Revisa el respaldo antes de continuar."
                );
            }
        }
        return Err(e.context("Activación detenida. Se revirtieron los movimientos confirmados. Comprueba el destino antes de reanudar"));
    }
    Ok(())
}
