use super::*;
use mtp_windows::wpd::{self, Device, ObjectInfo};
use std::collections::BTreeMap;
use std::io;

fn children(d: &Device, id: &str) -> Result<Vec<ObjectInfo>> {
    retry_read(|| d.children(id))?
        .iter()
        .map(|k| retry_read(|| d.info(k)))
        .collect()
}
fn retry_read<T>(mut read: impl FnMut() -> Result<T>) -> Result<T> {
    // Only replay idempotent requests. A timed-out write may have succeeded.
    for pause in [2, 5] {
        match read() {
            Err(e) if wpd::hresult(&e) == Some(0x80070079u32 as i32) => {
                std::thread::sleep(std::time::Duration::from_secs(pause));
            }
            other => return other,
        }
    }
    read()
}
// WPD can repeat a handle during enumeration, or return two handles for
// the same path after an interrupted upload. Never choose by order alone.
fn unique_entries(
    items: Vec<ObjectInfo>,
    prefix: &str,
    mut hash: impl FnMut(&ObjectInfo) -> Result<[u8; 32]>,
    log: Log,
) -> Result<Vec<ObjectInfo>> {
    let mut by_name = BTreeMap::new();
    let mut unique: Vec<ObjectInfo> = Vec::new();
    for item in items {
        safe(&item.name)?;
        let key = item.name.to_uppercase();
        let Some(&index) = by_name.get(&key) else {
            by_name.insert(key, unique.len());
            unique.push(item);
            continue;
        };
        let first: &ObjectInfo = &unique[index];
        let path = format!("{prefix}{}", item.name);
        log(format!("Detalle MTP · Ruta anunciada dos veces · {path}"));
        log(format!(
            "Detalle MTP · {} ({} bytes) y {} ({} bytes)",
            first.id, first.size, item.id, item.size
        ));
        ensure!(
            first.name == item.name && first.is_folder == item.is_folder,
            "Nombres incompatibles: {} y {path}",
            first.name
        );
        if first.id == item.id && first.size == item.size {
            log(format!(
                "Detalle MTP · Identificador repetido {}. Se leerá una sola vez.",
                item.id
            ));
            continue;
        }
        let a = hash(first);
        let b = hash(&item);
        for (object, value) in [(first, &a), (&item, &b)] {
            let detail = match value {
                Ok(h) => h.iter().map(|x| format!("{x:02x}")).collect(),
                Err(e) => format!("Error de lectura {e:#}"),
            };
            log(format!("Detalle MTP · {} SHA-256 {detail}", object.id));
        }
        let same = a? == b?;
        ensure!(
            first.size == item.size && same,
            "MTP muestra contenidos distintos en {path}. Se detuvo la operación. Reinicia MTP y vuelve a comprobar."
        );
        log("Detalle MTP · Coincidencia SHA-256. Se cuenta una vez, sin borrar archivos.".into());
    }
    Ok(unique)
}
fn find(d: &Device, id: &str, name: &str) -> Result<Option<String>> {
    let mut matches = children(d, id)?
        .into_iter()
        .filter(|x| x.name.eq_ignore_ascii_case(name));
    let Some(x) = matches.next() else {
        return Ok(None);
    };
    ensure!(
        x.is_folder && matches.next().is_none(),
        "Carpeta MTP ambigua o inválida: {name}"
    );
    Ok(Some(x.id))
}
fn folder(d: &Device, id: &str, name: &str) -> Result<String> {
    find(d, id, name)?.with_context(|| format!("MTP: falta {name}"))
}
pub struct Remote {
    d: Device,
    store: String,
    ultimate: String,
    pub identity: String,
    _com: wpd::Com,
}
// Only for resolving aliases within one read. IDs can be reused after a move or restart.
type AliasHashes = BTreeMap<(String, String, u64, bool), [u8; 32]>;
impl Remote {
    fn entries(
        &self,
        id: &str,
        prefix: &str,
        log: Log,
        memo: &mut AliasHashes,
    ) -> Result<Vec<ObjectInfo>> {
        unique_entries(
            children(&self.d, id)?,
            prefix,
            |x| {
                let key = (
                    format!("{prefix}{}", x.name),
                    x.id.clone(),
                    x.size,
                    x.is_folder,
                );
                if let Some(hash) = memo.get(&key) {
                    return Ok(*hash);
                }
                let hash = if !x.is_folder {
                    digest(self.d.download(&x.id)?, x.size)?
                } else {
                    let mut tree = Tree::new();
                    self.walk(
                        &x.id,
                        &format!("{prefix}{}/", x.name),
                        &mut tree,
                        None,
                        log,
                        memo,
                    )?;
                    log(format!(
                        "Detalle MTP · {} contiene {} elementos y {} bytes",
                        x.id,
                        tree.len(),
                        bytes(&tree)
                    ));
                    tree_hash(&tree)
                };
                memo.insert(key, hash);
                Ok(hash)
            },
            log,
        )
    }
    pub fn open(log: Log) -> Result<Self> {
        Self::connect(log, None)?.map_err(|_| {
            anyhow::anyhow!(
                "Switch detectada. Crea ultimate/mods desde la pantalla de sincronización."
            )
        })
    }
    fn connect(log: Log, prepare: Option<&str>) -> Result<Result<Self, String>> {
        let com = wpd::Com::init()?;
        let mut found = None;
        for info in wpd::list_devices()? {
            log(format!("MTP · {}", info.name));
            let d = match Device::open(&info.id) {
                Ok(d) => d,
                Err(e) => {
                    log(format!("No se pudo abrir {} · {e:#}", info.name));
                    continue;
                }
            };
            for s in d.storages()? {
                log(format!("Almacenamiento · {}", s.name));
                if !switch_storage(&info.name, &s.name) {
                    continue;
                }
                let sd = setup_storage(&info.name, &s.name);
                if !sd {
                    let Some(u) = find(&d, &s.id, "ultimate")? else {
                        continue;
                    };
                    if find(&d, &u, "mods")?.is_none() {
                        continue;
                    }
                }
                ensure!(
                    found.is_none(),
                    "Se detectaron varios destinos. Conecta solo una Switch."
                );
                found = Some((
                    info.id.clone(),
                    s.id,
                    format!("{} / {}", info.name, s.name),
                    sd,
                ));
            }
        }
        let (id, store, title, sd) =
            found.context("No se encontró la microSD por MTP. Revisa DBI y el cable USB.")?;
        let d = Device::open(&id)?;
        let identity = format!("{id}:{store}:{title}");
        let mut parent = store.clone();
        for part in ["ultimate", "mods"] {
            let child = match find(&d, &parent, part)? {
                Some(x) => x,
                None => {
                    ensure!(sd, "No se encuentra ultimate/mods en la microSD.");
                    let key = format!(
                        "{identity}:{}:{}",
                        d.serial_number().unwrap_or_default(),
                        d.storage_info(&store)?.capacity
                    );
                    if !setup_allowed(prepare, &key)? {
                        log(format!("Destino MTP · {title}"));
                        log("Switch detectada · Falta ultimate/mods en la microSD".into());
                        return Ok(Err(key));
                    }
                    d.create_folder(&parent, part)?;
                    log(format!("Carpeta creada · {part}"));
                    folder(&d, &parent, part)?
                }
            };
            if part == "ultimate" {
                parent = child;
            }
        }
        log(format!("Destino MTP · {title} / ultimate / mods"));
        Ok(Ok(Self {
            d,
            store,
            ultimate: parent,
            identity,
            _com: com,
        }))
    }
    fn walk(
        &self,
        id: &str,
        prefix: &str,
        out: &mut Tree,
        dest: Option<&Path>,
        log: Log,
        memo: &mut AliasHashes,
    ) -> Result<()> {
        ensure!(
            prefix.matches('/').count() < 128,
            "Demasiados niveles en MTP"
        );
        let items = self.entries(id, prefix, log, memo)?;
        let count = items.len();
        for (i, item) in items.into_iter().enumerate() {
            let key = format!("{prefix}{}", item.name);
            if item.is_folder {
                if prefix.is_empty() {
                    log(format!("MTP · Mod {} / {count} · {key}", i + 1));
                }
                if let Some(p) = dest {
                    fs::create_dir(p.join(&key))?;
                }
                out.insert(key.clone(), None);
                self.walk(&item.id, &format!("{key}/"), out, dest, log, memo)?;
            } else {
                ensure!(!prefix.is_empty(), "Archivo suelto en MTP: {key}");
                let hash = if let Some(p) = dest {
                    let mut stream =
                        retry_read(|| self.d.download(&item.id)).with_context(|| key.clone())?;
                    let mut file = fs::File::create_new(p.join(&key))?;
                    ensure!(
                        io::copy(&mut stream, &mut file)? == item.size,
                        "Descarga incompleta: {key}"
                    );
                    drop(file);
                    digest(fs::File::open(p.join(&key))?, item.size)?
                } else {
                    retry_read(|| digest(self.d.download(&item.id)?, item.size))
                        .with_context(|| key.clone())?
                };
                out.insert(key, Some((item.size, hash)));
                if out.len().is_multiple_of(50) || item.size >= 32 << 20 {
                    log(format!(
                        "Lectura MTP · {} elementos · {} MiB",
                        out.len(),
                        bytes(out) >> 20
                    ));
                }
            }
        }
        Ok(())
    }
    pub fn read(&self, name: &str, dest: Option<&Path>, log: Log) -> Result<Tree> {
        let mut t = Tree::new();
        log(format!("Leyendo por MTP · ultimate/{name}"));
        self.walk(
            &folder(&self.d, &self.ultimate, name)?,
            "",
            &mut t,
            dest,
            log,
            &mut AliasHashes::new(),
        )?;
        log(format!(
            "Lectura MTP completa · {} mods · {} archivos · {} MiB",
            mods(&t).len(),
            t.values().flatten().count(),
            bytes(&t) >> 20
        ));
        Ok(t)
    }
    fn mod_ids(&self) -> Result<BTreeMap<String, String>> {
        let root = folder(&self.d, &self.ultimate, "mods")?;
        let mut names = Names::new();
        let mut ids = BTreeMap::new();
        for x in children(&self.d, &root)? {
            safe(&x.name)?;
            ensure!(
                x.is_folder && names.insert(x.name.to_uppercase()),
                "Destino ambiguo o archivo suelto: {}",
                x.name
            );
            ids.insert(x.name, x.id);
        }
        Ok(ids)
    }
    pub fn names(&self) -> Result<Names> {
        Ok(self.mod_ids()?.into_keys().collect())
    }
    fn selected(&self, ids: &BTreeMap<String, String>, names: &Names, log: Log) -> Result<Tree> {
        let mut result = Tree::new();
        for (i, name) in names.iter().enumerate() {
            let id = ids
                .get(name)
                .with_context(|| format!("No se encuentra {name}"))?;
            log(format!("MTP · Mod {} / {} · {name}", i + 1, names.len()));
            result.insert(name.clone(), None);
            self.walk(
                id,
                &format!("{name}/"),
                &mut result,
                None,
                log,
                &mut AliasHashes::new(),
            )?;
        }
        log(format!("Selección MTP revisada · {} mods", names.len()));
        Ok(result)
    }
    pub fn quick(&self, pc: &Tree, previous: &Tree, log: Log) -> Result<Tree> {
        let ids = self.mod_ids()?;
        let live: Names = ids.keys().cloned().collect();
        let selected = catalog::select(pc, previous, &live)?;
        log(format!(
            "Análisis rápido · {} carpetas detectadas · {} para leer por USB · {} de la referencia",
            live.len(),
            selected.len(),
            live.len() - selected.len()
        ));
        let mut sd = catalog::subset(previous, &live.difference(&selected).cloned().collect());
        sd.extend(self.selected(&ids, &selected, log)?);
        Ok(sd)
    }
    fn verify_selected(&self, expected: &Tree, names: &Names, log: Log) -> Result<()> {
        let ids = self.mod_ids()?;
        ensure!(
            ids.keys().eq(mods(expected).iter()),
            "La lista de mods cambió. Vuelve a analizar."
        );
        ensure!(
            self.selected(&ids, names, log)? == catalog::subset(expected, names),
            "Diferencia en los mods seleccionados"
        );
        Ok(())
    }
    pub fn check(&self, tree: &Tree) -> Result<()> {
        let s = self.d.storage_info(&self.store)?;
        space(s.free, bytes(tree))?;
        if !s
            .file_system
            .unwrap_or_default()
            .eq_ignore_ascii_case("exfat")
        {
            fat(tree)?;
        }
        Ok(())
    }
    fn rename(&self, a: &str, b: &str) -> Result<()> {
        let d = &self.d;
        let u = &self.ultimate;
        ensure!(find(d, u, b)?.is_none(), "Ya existe {b}");
        let id = folder(d, u, a)?;
        d.rename(&id, b)?;
        ensure!(
            folder(d, u, b).is_ok() && find(d, u, a)?.is_none(),
            "El servidor no confirmó el cambio de {a} a {b}. Inspecciona ultimate."
        );
        Ok(())
    }
    pub fn pending(&self, dirs: &[PathBuf]) -> Result<String> {
        let names: Names = children(&self.d, &self.ultimate)?
            .into_iter()
            .filter(|x| x.is_folder)
            .map(|x| x.name)
            .collect();
        let mut jobs = vec![];
        for dir in dirs.iter().filter(|d| d.is_dir()) {
            for entry in fs::read_dir(dir)? {
                let e = entry?;
                let job = e.file_name().to_string_lossy().to_string();
                if chrono::NaiveDateTime::parse_from_str(&job, "MOSAIC-%Y-%m-%d_%H%M%S").is_err()
                    || !e.file_type()?.is_dir()
                {
                    continue;
                }
                let old = format!("{job}-anterior");
                if names.contains(&delta_stage(&job)) {
                    if let Some(archive) = find(&self.d, &self.ultimate, &old)?
                        && !self.d.children(&archive)?.is_empty()
                    {
                        continue;
                    }
                    let stage = folder(&self.d, &self.ultimate, &delta_stage(&job))?;
                    if self.d.children(&stage)?.is_empty() && names.contains(&old) {
                        continue;
                    }
                    jobs.push(job);
                } else if !names.contains(&old)
                    && (names.contains(&format!("{job}-nuevo"))
                        || names.contains(&short_stage(&job)))
                {
                    jobs.push(job);
                }
            }
        }
        jobs.sort();
        jobs.dedup();
        ensure!(
            jobs.len() == 1,
            "Se esperaba una preparación pendiente asociada a esta PC. Se encontraron {}.",
            jobs.len()
        );
        Ok(jobs.remove(0))
    }
    pub fn apply(
        &self,
        src: &Path,
        preview: &Preview,
        plan: &Plan,
        delta: &Tree,
        job: &str,
        log: Log,
    ) -> Result<()> {
        let pc = &preview.pc;
        let sd = &preview.sd;
        let resume = preview.resumed();
        let d = &self.d;
        let incremental = !resume || find(d, &self.ultimate, &delta_stage(job))?.is_some();
        let stage = if incremental {
            delta_stage(job)
        } else {
            short_stage(job)
        };
        let old = format!("{job}-anterior");
        let temp = format!("{job}-carga");
        let upload = if incremental { delta } else { pc };
        if incremental {
            let prepared = if resume {
                folder(d, &self.ultimate, &stage)?
            } else {
                ensure!(
                    find(d, &self.ultimate, &stage)?.is_none()
                        && find(d, &self.ultimate, &old)?.is_none(),
                    "Ya existe una preparación con este identificador"
                );
                d.create_folder(&self.ultimate, &stage)?
            };
            log(format!(
                "Preparando cambios en ultimate/{stage} · versiones anteriores en ultimate/{old}"
            ));
            // Exercise Move using an empty archive before transferring data or touching active mods.
            if let Some(archive) = find(d, &self.ultimate, &old)? {
                ensure!(
                    resume && d.children(&archive)?.is_empty(),
                    "El archivo de mods anteriores ya contiene datos"
                );
            } else {
                if find(d, &prepared, &old)?.is_none() {
                    d.create_folder(&prepared, &old)?;
                }
                self.move_folder(&prepared,&self.ultimate,&old).context("El servidor no confirmó el movimiento de prueba. No se modificó la biblioteca activa. Usa la SD directa")?;
                ensure!(
                    d.children(&folder(d, &self.ultimate, &old)?)?.is_empty(),
                    "La carpeta para apartar mods debe estar vacía"
                );
            }
        } else {
            log("Continuando una carga completa iniciada por la versión anterior".into());
            for n in [&temp, &old] {
                ensure!(find(d, &self.ultimate, n)?.is_none(), "Ya existe {n}");
            }
            if resume {
                let previous = format!("{job}-nuevo");
                if find(d, &self.ultimate, &previous)?.is_some() {
                    self.rename(&previous, &stage)?;
                }
                log(format!("Verificando la carga parcial en ultimate/{stage}"));
            }
        }
        let mut ids = BTreeMap::from([(String::new(), folder(d, &self.ultimate, &stage)?)]);
        let mut existing = BTreeMap::new();
        if resume {
            log("Verificando la carga parcial · Leyendo lo que ya llegó al Switch para evitar reenvíos.".into());
            self.partial(
                &ids[""],
                "",
                upload,
                &mut existing,
                log,
                &mut AliasHashes::new(),
            )?;
            log(format!(
                "{} elementos verificados en la carga parcial",
                existing.len()
            ));
        }
        let missing = upload.len() - existing.len();
        if missing == 0 {
            log("Correcto · La carga temporal coincide con la PC. No hace falta volver a subir archivos.".into());
        } else {
            log(format!(
                "Carga pendiente · {missing} de {} elementos (archivos y carpetas)",
                upload.len()
            ));
        }
        let mut sent = 0;
        for (k, v) in upload {
            let (parent, name) = k.rsplit_once('/').unwrap_or(("", k));
            let id = ids.get(parent).context("Carpeta MTP ausente")?;
            if let Some(found) = existing.remove(k) {
                if v.is_none() {
                    ids.insert(k.clone(), found);
                }
                continue;
            } else if let Some((size, hash)) = v {
                for attempt in 0..3 {
                    match d.upload(id, name, fs::File::open(src.join(k))?, *size, |_| {}) {
                        Ok(()) => break,
                        Err(e) if attempt < 2 => {
                            log(format!(
                                "Revisando transferencia interrumpida · {name} · {e:#}"
                            ));
                            std::thread::sleep(std::time::Duration::from_secs(3));
                            if let Some(item) = children(d, id)?
                                .into_iter()
                                .find(|x| x.name.eq_ignore_ascii_case(name))
                            {
                                ensure!(
                                    item.size == *size
                                        && digest(d.download(&item.id)?, *size)? == *hash,
                                    "Archivo temporal incompleto: {k}"
                                );
                                break;
                            }
                        }
                        Err(e) => return Err(e.context(format!("Subir {k}"))),
                    }
                }
            } else {
                let child = d.create_folder(id, name)?;
                ids.insert(k.clone(), child);
            }
            sent += 1;
            if sent == 1 || sent % 25 == 0 || sent == missing {
                log(format!("Subiendo · {} / {} · {}", sent, missing, base(k)));
            }
        }
        if missing != 0 || !resume {
            log("Verificando la preparación MTP · Comparando la copia temporal con la PC.".into());
            ensure!(
                self.read(&stage, None, log)? == *upload,
                "La copia temporal difiere de la PC"
            );
        }
        if incremental {
            log("Revisando los mods de la SD que se van a apartar · Comprobando que sigan iguales al plan.".into());
            self.verify_selected(sd, &plan.remove, log)?;
        } else {
            log("Comprobando la biblioteca activa contra el respaldo".into());
            ensure!(
                self.read("mods", None, log)? == *sd,
                "La biblioteca cambió desde el respaldo"
            );
        }
        ensure!(
            index(src)? == preview.local,
            "Cambió la biblioteca local. Analiza de nuevo."
        );
        let moves = if incremental {
            delta_moves(plan, &stage, &old)
        } else {
            vec![
                (("".into(), "mods".into()), ("".into(), old.clone())),
                (("".into(), stage), ("".into(), "mods".into())),
            ]
        };
        log("Activando cambios en el Switch".into());
        let mut pending_read = None;
        activate(
            &moves,
            |(from, name), (to, new_name)| {
                if !incremental {
                    return self.rename(name, new_name);
                }
                let parent = folder(d, &self.ultimate, from)?;
                let dest = folder(d, &self.ultimate, to)?;
                self.move_folder(&parent, &dest, name)
                    .with_context(|| format!("Mover {name} de {from} a {to}"))
            },
            || {
                log("Verificación final de ultimate/mods".into());
                let verified = if incremental {
                    self.verify_selected(pc, &plan.write, log)
                } else {
                    self.read("mods", None, log).and_then(|actual| {
                        ensure!(actual == *pc, "Falló la verificación MTP final");
                        Ok(())
                    })
                };
                match verified {
                    Ok(()) => (),
                    // Some servers still address the children by the old folder
                    // path until the user restarts the USB session. Both trees
                    // were verified before the swap. Never report success here.
                    Err(e)
                        if wpd::hresult(&e) == Some(0x80004005u32 as i32)
                            && format!("{e:#}").contains("for reading") =>
                    {
                        pending_read = Some(e)
                    }
                    Err(e) => return Err(e),
                }
                Ok(())
            },
        )?;
        log(format!("Anterior en ultimate/{old}"));
        if let Some(e) = pending_read {
            log(format!("Detalle MTP · {e:#}"));
            bail!(
                "Verificación pendiente. Los cambios ya se aplicaron. Reinicia MTP y pulsa Análisis rápido para comprobarlos. No repitas la transferencia."
            );
        }
        Ok(())
    }
    fn move_folder(&self, from: &str, to: &str, name: &str) -> Result<()> {
        let d = &self.d;
        let id = folder(d, from, name)?;
        ensure!(
            find(d, to, name)?.is_none(),
            "Ya existe {name} en el destino"
        );
        let result = d.move_object(&id, to);
        if find(d, from, name)?.is_none() && find(d, to, name)?.is_some() {
            return Ok(());
        }
        result?;
        bail!("El servidor no confirmó el movimiento de {name}")
    }
    fn partial(
        &self,
        id: &str,
        prefix: &str,
        pc: &Tree,
        existing: &mut BTreeMap<String, String>,
        log: Log,
        memo: &mut AliasHashes,
    ) -> Result<()> {
        for item in self.entries(id, prefix, log, memo)? {
            let key = format!("{prefix}{}", item.name);
            let expected = pc
                .get(&key)
                .with_context(|| format!("Elemento ajeno al plan en la carga parcial: {key}"))?;
            ensure!(
                expected.is_none() == item.is_folder
                    && existing.insert(key.clone(), item.id.clone()).is_none(),
                "Entrada incompatible: {key}"
            );
            if existing.len().is_multiple_of(100) {
                log(format!(
                    "Carga parcial · {} elementos revisados",
                    existing.len()
                ));
            }
            if let Some((size, hash)) = expected {
                ensure!(
                    *size == item.size
                        && retry_read(|| digest(
                            self.d.download(&item.id).with_context(|| format!(
                                "No se pudo leer {key}. Reinicia el servidor MTP y recupera el plan"
                            ))?,
                            *size
                        ))? == *hash,
                    "Archivo temporal incompleto: {key}"
                );
            } else {
                if prefix.is_empty() {
                    log(format!("Revisando · {key}"));
                }
                self.partial(&item.id, &format!("{key}/"), pc, existing, log, memo)?;
            }
        }
        Ok(())
    }
}
fn tree_hash(tree: &Tree) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    for (key, entry) in tree {
        h.update((key.len() as u64).to_le_bytes());
        h.update(key.as_bytes());
        h.update([entry.is_some() as u8]);
        if let Some((size, hash)) = entry {
            h.update(size.to_le_bytes());
            h.update(hash);
        }
    }
    h.finalize().into()
}
fn delta_stage(job: &str) -> String {
    format!("d{}", &short_stage(job)[1..])
}
type Location = (String, String);
fn delta_moves(p: &Plan, stage: &str, old: &str) -> Vec<(Location, Location)> {
    let moves =
        |a: &str, b: &str, k: &String| ((a.to_owned(), k.clone()), (b.to_owned(), k.clone()));
    p.remove
        .iter()
        .map(|k| moves("mods", old, k))
        .chain(p.write.iter().map(|k| moves(stage, "mods", k)))
        .collect()
}
fn short_stage(job: &str) -> String {
    use sha2::{Digest, Sha256};
    let h = Sha256::digest(job.as_bytes());
    format!("s{:02x}{:02x}", h[0], h[1])
}

#[cfg(test)]
mod tests {
    use super::*;
    fn item(id: &str) -> ObjectInfo {
        ObjectInfo {
            id: id.into(),
            name: "texture.nutexb".into(),
            is_folder: false,
            size: 42,
        }
    }
    #[test]
    fn repeated_directories_require_matching_contents() {
        let mut a = item("a");
        a.is_folder = true;
        let mut b = a.clone();
        b.id = "b".into();
        let dirs = vec![a, b];
        let mut tree = Tree::from([("mod/c00/file".into(), Some((1, [5; 32])))]);
        let first = tree_hash(&tree);
        assert_eq!(
            unique_entries(dirs.clone(), "mod/", |_| Ok(first), &|_| {})
                .unwrap()
                .len(),
            1
        );
        tree.insert("mod/c00/empty".into(), None);
        assert!(
            unique_entries(
                dirs,
                "mod/",
                |x| Ok(if x.id == "a" { first } else { tree_hash(&tree) }),
                &|_| {}
            )
            .is_err()
        );
    }
    #[test]
    fn unreadable_alias_preserves_cause_and_does_not_report_success() {
        let logs = std::cell::RefCell::new(Vec::new());
        let error = unique_entries(
            vec![item("a"), item("b")],
            "mod/",
            |x| {
                if x.id == "a" {
                    Ok([3; 32])
                } else {
                    bail!("opening b for reading")
                }
            },
            &|line| logs.borrow_mut().push(line),
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("opening b for reading"));
        assert!(
            !logs
                .borrow()
                .iter()
                .any(|line| line.contains("Coincidencia"))
        );
    }
    #[test]
    fn repeated_handle_has_one_entry() {
        let entries = unique_entries(
            vec![item("a"), item("a")],
            "mod/",
            |_| panic!("repeated handle"),
            &|_| {},
        )
        .unwrap();
        assert_eq!(entries.len(), 1);
    }
    #[test]
    fn aliases_must_match_exactly() {
        let pair = || vec![item("a"), item("b")];
        let result = unique_entries(pair(), "mod/", |_| Ok([5; 32]), &|_| {}).unwrap();
        assert_eq!(result.len(), 1);
        assert!(unique_entries(pair(), "mod/", |x| Ok([x.id.as_bytes()[0]; 32]), &|_| {}).is_err());
        assert!(unique_entries(pair(), "mod/", |_| bail!("unreadable"), &|_| {}).is_err());
        let mut different = pair();
        different[1].name.make_ascii_uppercase();
        assert!(unique_entries(different, "mod/", |_| Ok([5; 32]), &|_| {}).is_err());
    }
    #[test]
    fn move_only_changed_mods() {
        let p = Plan {
            write: Names::from(["added".into(), "changed".into()]),
            remove: Names::from(["changed".into(), "removed".into()]),
        };
        let moves = delta_moves(&p, "stage", "old");
        assert_eq!(moves.len(), 4);
        assert!(
            moves[..2].iter().all(|((a, n), (b, m))| a == "mods"
                && b == "old"
                && n == m
                && p.remove.contains(n))
        );
        assert!(
            moves[2..].iter().all(|((a, n), (b, m))| a == "stage"
                && b == "mods"
                && n == m
                && p.write.contains(n))
        );
    }
}

fn setup_allowed(request: Option<&str>, current: &str) -> Result<bool> {
    let Some(expected) = request else {
        return Ok(false);
    };
    ensure!(
        current == expected,
        "El destino ha cambiado. Vuelve a detectar la Switch."
    );
    Ok(true)
}
pub(super) fn setup_storage(device: &str, storage: &str) -> bool {
    switch_storage(device, storage)
        && matches!(
            storage.trim().to_ascii_lowercase().as_str(),
            "1: sd card" | "sd card" | "microsd" | "1: microsd"
        )
}
pub fn detect_mtp(log: Log, prepare: Option<&str>) -> Result<Option<String>> {
    Ok(Remote::connect(log, prepare)?.err())
}
#[cfg(test)]
#[test]
fn setup_requires_matching_explicit_request() {
    assert!(!setup_allowed(None, "a").unwrap());
    assert!(setup_allowed(Some("a"), "b").is_err());
    assert!(setup_allowed(Some("a"), "a").unwrap());
    assert!(setup_storage("Switch", "1: SD Card"));
    for store in [
        "5: SD Card install",
        "2: Nand USER",
        "DBILogs",
        "4: Installed games",
    ] {
        assert!(!setup_storage("Switch", store));
    }
    assert!(!setup_storage("Phone", "SD Card"));
}
pub(super) fn switch_storage(device: &str, storage: &str) -> bool {
    let label = storage.to_lowercase();
    if [
        "nand",
        "system",
        "internal",
        "emmc",
        "memoria interna",
        "sistema",
        "save data",
        "gamecard",
        "install",
        "dbilogs",
        "7: saves",
        "8: album",
    ]
    .iter()
    .any(|x| label.contains(x))
    {
        return false;
    }
    let model = device.to_lowercase();
    ["switch", "dbi", "nxmtp", "haze", "sphaira"]
        .iter()
        .any(|x| model.contains(x))
        || (label.contains("sd")
            && (model.contains("nintendo")
                || model.contains("mtp server")
                || model.contains("nx-")))
}
pub(super) struct ProfileDir<'a>(&'a Device, String);
impl Remote {
    pub(super) fn profile_root(&self) -> Result<ProfileDir<'_>> {
        let a = folder(&self.d, &self.ultimate, "arcropolis")?;
        Ok(ProfileDir(&self.d, folder(&self.d, &a, "config")?))
    }
}
impl ProfileDir<'_> {
    fn file(&self, name: &str) -> Result<ObjectInfo> {
        let files: Vec<_> = children(self.0, &self.1)?
            .into_iter()
            .filter(|x| x.name.eq_ignore_ascii_case(name))
            .collect();
        ensure!(
            files.len() == 1
                && !files[0].is_folder
                && files[0].name == name
                && files[0].size <= 1048576,
            "Archivo inexistente, ambiguo o inválido: {name}"
        );
        Ok(files.into_iter().next().unwrap())
    }
    fn vacant(&self, name: &str) -> Result<()> {
        ensure!(
            !children(self.0, &self.1)?
                .iter()
                .any(|x| x.name.eq_ignore_ascii_case(name)),
            "Ya existe {name}"
        );
        Ok(())
    }
}
impl arc::Dir for ProfileDir<'_> {
    fn folders(&self) -> Result<Vec<String>> {
        Ok(children(self.0, &self.1)?
            .into_iter()
            .filter(|x| x.is_folder)
            .map(|x| x.name)
            .collect())
    }
    fn child(&self, name: &str) -> Result<Self> {
        Ok(Self(self.0, folder(self.0, &self.1, name)?))
    }
    fn read(&self, name: &str) -> Result<Vec<u8>> {
        use std::io::Read;
        let file = self.file(name)?;
        retry_read(|| {
            let mut buf = vec![];
            self.0
                .download(&file.id)?
                .take(file.size + 1)
                .read_to_end(&mut buf)?;
            ensure!(buf.len() as u64 == file.size, "Lectura incompleta: {name}");
            Ok(buf)
        })
    }
    fn create(&self, name: &str, data: &[u8]) -> Result<()> {
        self.vacant(name)?;
        Ok(self
            .0
            .upload(&self.1, name, data, data.len() as u64, |_| {})?)
    }
    fn rename(&self, old: &str, new: &str) -> Result<()> {
        self.vacant(new)?;
        let id = self.file(old)?.id;
        self.0.rename(&id, new)?;
        Ok(())
    }
}
