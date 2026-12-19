use super::*;
use sha2::{Digest, Sha256};

// Keep the snapshot local to this Windows account and device/source pair.
fn path(o: &Options, identity: &str) -> Result<PathBuf> {
    let key = Sha256::digest(format!("{identity}\0{}", o.source.to_uppercase()).as_bytes());
    let home = std::env::var_os("LOCALAPPDATA").context("Falta LOCALAPPDATA")?;
    Ok(PathBuf::from(home)
        .join("SmashSync")
        .join(format!("catalog-{key:x}.json")))
}
pub fn save(o: &Options, identity: &str, tree: &Tree, log: Log) -> Result<()> {
    let file = path(o, identity)?;
    fs::create_dir_all(file.parent().unwrap())?;
    let tmp = file.with_extension(format!("{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec(tree)?)?;
    fs::rename(tmp, file)?;
    log("Referencia local actualizada.".into());
    Ok(())
}
pub fn journal(o: &Options, id: &str) -> Result<PathBuf> {
    Ok(path(o, id)?.with_extension("pending"))
}
pub fn record(o: &Options, id: &str, job: &str, t: &Tree) -> Result<()> {
    let dir = journal(o, id)?.join(job);
    fs::create_dir_all(&dir)?;
    fs::write(dir.join("before.json"), serde_json::to_vec(t)?)?;
    Ok(())
}
pub fn pending_tree(o: &Options, id: &str, job: &str) -> Result<Tree> {
    validate(&fs::read(journal(o, id)?.join(job).join("before.json"))?)
}
pub fn load(o: &Options, identity: &str) -> Result<Tree> {
    let data = fs::read(path(o, identity)?)
        .context("Sin referencia para esta biblioteca y dispositivo. Pulsa Verificar todo")?;
    validate(&data)
}
fn validate(data: &[u8]) -> Result<Tree> {
    let t: Tree = serde_json::from_slice(data)?;
    for (k, v) in &t {
        for part in k.split('/') {
            safe(part)?;
        }
        ensure!(v.is_none() || k.contains('/'), "Referencia inválida");
        if let Some((parent, _)) = k.rsplit_once('/') {
            ensure!(t.get(parent) == Some(&None), "Referencia incompleta");
        }
    }
    Ok(t)
}
pub fn select(pc: &Tree, previous: &Tree, live: &Names) -> Result<Names> {
    let changes = plan(pc, previous, &|_| {})?;
    let known = mods(previous);
    Ok(live
        .iter()
        .filter(|m| {
            !known.contains(*m) || changes.remove.contains(*m) || changes.write.contains(*m)
        })
        .cloned()
        .collect())
}
pub fn subset(t: &Tree, names: &Names) -> Tree {
    t.iter()
        .filter(|(k, _)| names.contains(base(k)))
        .map(|(k, v)| (k.clone(), *v))
        .collect()
}
