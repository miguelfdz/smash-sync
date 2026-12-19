use super::*;
use std::{collections::BTreeMap, io::Write};

pub(super) trait Dir: Sized {
    fn folders(&self) -> Result<Vec<String>>;
    fn child(&self, name: &str) -> Result<Self>;
    fn read(&self, name: &str) -> Result<Vec<u8>>;
    fn create(&self, name: &str, data: &[u8]) -> Result<()>;
    fn rename(&self, old: &str, new: &str) -> Result<()>;
}

impl Dir for PathBuf {
    fn folders(&self) -> Result<Vec<String>> {
        let mut names = vec![];
        for e in fs::read_dir(self)? {
            let e = e?;
            if plain(&e.path())?.is_dir() {
                names.push(e.file_name().to_string_lossy().into_owned());
            }
        }
        Ok(names)
    }
    fn child(&self, name: &str) -> Result<Self> {
        clean_path(&self.join(name))
    }
    fn read(&self, name: &str) -> Result<Vec<u8>> {
        let p = clean_path(&self.join(name))?;
        ensure!(plain(&p)?.len() <= 1048576, "Perfil demasiado grande");
        Ok(fs::read(p)?)
    }
    fn create(&self, name: &str, data: &[u8]) -> Result<()> {
        let mut file = fs::File::create_new(self.join(name))?;
        file.write_all(data)?;
        Ok(file.sync_all()?)
    }
    fn rename(&self, old: &str, new: &str) -> Result<()> {
        ensure!(!self.join(new).try_exists()?, "Ya existe {new}");
        fs::rename(self.join(old), self.join(new))?;
        Ok(())
    }
}

fn account<D: Dir>(d: &D) -> Result<D> {
    let ids: Vec<_> = d
        .folders()?
        .into_iter()
        .filter(|n| n.parse::<u64>().is_ok())
        .collect();
    ensure!(
        ids.len() == 1,
        "Falta una cuenta única de Switch ({} encontradas)",
        ids.len()
    );
    d.child(&ids[0])
}

fn hash(name: &str) -> Result<u64> {
    let path = format!("sd:/ultimate/mods/{name}");
    ensure!(path.len() <= 255, "Ruta demasiado larga para Hash40");
    Ok(((path.len() as u64) << 32) | u64::from(crc32fast::hash(path.as_bytes())))
}

fn enable<D: Dir>(root: D, names: &Names, log: Log) -> Result<()> {
    let dir = account(&account(&root)?)?;
    let version = String::from_utf8(dir.read("version")?)?;
    ensure!(
        matches!(
            version.trim(),
            "4.0.2"
                | "4.0.3"
                | "4.0.4"
                | "4.0.5"
                | "4.0.6"
                | "4.0.7"
                | "4.0.8"
                | "4.0.9"
                | "4.0.10"
                | "4.1.0"
                | "4.1.1"
                | "4.1.2"
                | "4.1.3"
                | "4.1.4"
        ),
        "Versión sin validar: {version}"
    );
    let current = dir.read("workspace")?;
    let workspace = std::str::from_utf8(&current)?;
    let list = dir.read("workspace_list")?;
    let map: BTreeMap<String, String> = serde_json::from_slice(&list)?;
    let preset = map.get(workspace).context("Perfil activo desconocido")?;
    safe(preset)?;
    ensure!(
        map.values()
            .filter(|p| p.eq_ignore_ascii_case(preset))
            .count()
            == 1
            && !matches!(
                preset.to_ascii_lowercase().as_str(),
                "mod_cache" | "workspace_list" | "workspace" | "version"
            ),
        "Perfil ambiguo"
    );
    let original = dir.read(preset)?;
    let mut ids: Vec<u64> = serde_json::from_slice(&original)?;
    ensure!(ids.iter().all(|v| *v < 1 << 40), "Perfil inválido");
    let before = ids.len();
    for name in names {
        let id = hash(name)?;
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    if ids.len() == before {
        log(format!(
            "ARCropolis · Ya estaban habilitados en {workspace}"
        ));
        return Ok(());
    }
    let data = serde_json::to_vec(&ids)?;
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S").to_string();
    let tmp = format!("SmashSync-{stamp}.tmp");
    let bak = format!("SmashSync-{stamp}.bak");
    dir.create(&tmp, &data)?;
    ensure!(dir.read(&tmp)? == data, "Temporal incorrecto");
    ensure!(
        dir.read("workspace")? == current
            && dir.read("workspace_list")? == list
            && dir.read(preset)? == original,
        "Cambió el perfil durante la operación"
    );
    log(format!(
        "ARCropolis · Perfil {workspace} · Respaldo de {preset} en {bak}"
    ));
    dir.rename(preset, &bak)?;
    if let Err(e) = dir.rename(&tmp, preset) {
        // A timeout may hide a successful rename. Never overwrite an existing preset.
        if dir.read(preset).is_ok_and(|bytes| bytes == data) {
            log("ARCropolis · Cambio comprobado tras reintento de lectura".into());
        } else {
            dir.rename(&bak, preset).with_context(|| {
                format!("Revisa {preset} y su respaldo {bak} antes de iniciar Smash")
            })?;
            return Err(e);
        }
    }
    ensure!(
        dir.read(preset)? == data,
        "No se confirmó {preset}. Respaldo: {bak}"
    );
    log(format!(
        "ARCropolis · {} mods habilitados en {workspace} · Perfil verificado",
        ids.len() - before
    ));
    Ok(())
}

pub(super) fn finish<D: Dir>(
    o: &Options,
    preview: &Preview,
    root: impl FnOnce() -> Result<D>,
    log: Log,
) {
    let names = preview.additions();
    if names.is_empty() {
        return;
    }
    if !o.enable_new {
        log("ARCropolis pendiente · Activación manual seleccionada".into());
        return;
    }
    log(format!(
        "ARCropolis · Revisando perfil para {} mods nuevos",
        names.len()
    ));
    if let Err(e) = root().and_then(|d| enable(d, &names, log)) {
        log(format!(
            "ARCropolis pendiente · {e:#}. Comprueba los mods nuevos en el gestor de ARCropolis."
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fixture() -> Result<(tempfile::TempDir, PathBuf)> {
        let root = tempfile::tempdir()?;
        let profile = root.path().join("11/22");
        fs::create_dir_all(&profile)?;
        for (file, content) in [
            ("version", "4.1.4"),
            ("workspace", "Casa"),
            ("workspace_list", r#"{"Default":"presets","Casa":"Casa"}"#),
            ("presets", "[12]"),
            ("Casa", "[34]"),
        ] {
            fs::write(profile.join(file), content)?;
        }
        Ok((root, profile))
    }
    #[test]
    fn only_additions_in_active_workspace() -> Result<()> {
        let (root, profile) = fixture()?;
        let preview = Preview {
            local: Index::new(),
            identity: String::new(),
            resume: None,
            pc: Tree::from([("Kirby Clay".into(), None), ("Off".into(), None)]),
            sd: Tree::from([("Off".into(), None), ("Removed".into(), None)]),
        };
        let names = preview.additions();
        for _ in 0..2 {
            enable(root.path().to_owned(), &names, &|_| {})?;
        }
        assert_eq!(profile.read("Casa")?, b"[34,123165358865]");
        assert_eq!(profile.read("presets")?, b"[12]");
        let backup = fs::read_dir(profile)?
            .flatten()
            .map(|x| x.path())
            .find(|x| x.extension().is_some_and(|x| x == "bak"))
            .unwrap();
        assert_eq!(fs::read(backup)?, b"[34]");
        Ok(())
    }
    #[test]
    fn ambiguous_or_invalid_profile_is_untouched() -> Result<()> {
        for (name, data) in [
            ("version", "5.0.0"),
            ("Casa", "{}"),
            ("workspace", "Unknown"),
            ("workspace_list", r#"{"Casa":"../presets"}"#),
            ("", ""),
        ] {
            let (root, profile) = fixture()?;
            if name.is_empty() {
                fs::create_dir(root.path().join("11/33"))?;
            } else {
                fs::write(profile.join(name), data)?;
            }
            assert!(
                enable(
                    root.path().to_owned(),
                    &Names::from(["New".into()]),
                    &|_| {}
                )
                .is_err()
            );
            assert_eq!(fs::read_dir(&profile)?.count(), 5);
            assert_eq!(profile.read("presets")?, b"[12]");
        }
        Ok(())
    }
}
