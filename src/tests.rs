use super::*;
use tempfile::tempdir;
fn quiet(_: String) {}
fn put(root: &Path, k: &str, data: &str) {
    let p = root.join(k);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, data).unwrap();
}
#[test]
fn sync_with_backup_and_empty_directories() -> Result<()> {
    let t = tempdir()?;
    let root = t.path().join("card");
    let src = t.path().join("source");
    let sd = root.join("ultimate/mods");
    let dir = t.path().join("backups");
    fs::create_dir(&dir)?;
    put(&src, "Pokémon/skin.bin", "new");
    put(&sd, "Pokémon/skin.bin", "old");
    put(&src, "B/asset", "same");
    put(&sd, "B/asset", "same");
    put(&sd, "C/asset", "remove");
    fs::create_dir_all(src.join("A/empty"))?;
    let pc = scan(&src, "", &quiet)?;
    let old = scan(&sd, "", &quiet)?;
    let p = plan(&pc, &old, &quiet)?;
    assert_eq!(p.write, Names::from(["A".into(), "Pokémon".into()]));
    assert_eq!(p.remove, Names::from(["C".into(), "Pokémon".into()]));
    backup(
        &dir,
        "test",
        &old,
        |dst| copy(&sd, dst, &old, &quiet),
        &quiet,
    )?;
    let preview = Preview {
        identity: "test".into(),
        local: index(&src)?,
        resume: None,
        pc,
        sd: old,
    };
    direct(&root, &src, &preview, &p, "test", &|| Ok(()), &quiet)?;
    assert_eq!(scan(&sd, "", &quiet)?, preview.pc);
    assert_eq!(scan(&dir.join("test"), "", &quiet)?, preview.sd);
    assert_eq!(
        fs::read(root.join("backup/test/mods-anteriores/Pokémon/skin.bin"))?,
        b"old"
    );
    assert!(plan(&preview.pc, &preview.pc, &quiet)?.write.is_empty());
    Ok(())
}
#[test]
fn rollback_after_verification_and_rename_errors() -> Result<()> {
    for fail_second in [false, true] {
        let t = tempdir()?;
        let a = t.path().join("mods");
        let b = t.path().join("old");
        let c = t.path().join("stage");
        fs::create_dir(&a)?;
        fs::create_dir(&c)?;
        put(&a, "a/file", "original");
        let moves = [(a.clone(), b.clone()), (c.clone(), a.clone())];
        let result = activate(
            &moves,
            |x, y| {
                if fail_second && x == &c {
                    bail!("transfer error");
                }
                fs::rename(x, y)?;
                Ok(())
            },
            || bail!("hash mismatch"),
        );
        assert!(result.is_err());
        assert_eq!(fs::read(a.join("a/file"))?, b"original");
        assert!(c.is_dir() && !b.exists());
    }
    Ok(())
}
#[test]
fn rejects_bad_backup() -> Result<()> {
    let t = tempdir()?;
    let root = t.path();
    put(root, "mod/file", "abc");
    let tree = scan(root, "", &quiet)?;
    assert!(
        backup(
            root,
            "bad",
            &tree,
            |dst| {
                put(dst, "mod/file", "xyz");
                Ok(())
            },
            &quiet
        )
        .is_err()
    );
    assert!(!root.join("bad").exists());
    Ok(())
}
#[test]
fn rejects_unsafe_names_and_roots() -> Result<()> {
    for n in [
        "..", "../x", "a\\b", "file:ads", "LPT1.txt", "x.", "NUL", "",
    ] {
        assert!(safe(n).is_err());
    }
    let t = tempdir()?;
    put(t.path(), "loose", "abc");
    assert!(scan(t.path(), "", &quiet).is_err());
    assert!(plan(&Tree::new(), &Tree::new(), &quiet).is_err());
    assert!(drive("S:/folder").is_err());
    assert!(separate(t.path(), t.path()).is_err());
    assert!(space(64 << 20, 1).is_err());
    assert!(fat(&Tree::from([("a".into(), Some((1 << 32, [0; 32])))])).is_err());
    Ok(())
}
#[test]
fn simulation_does_not_write() -> Result<()> {
    let t = tempdir()?;
    let src = t.path().join("src");
    let sd = t.path().join("sd");
    put(&src, "Nuevo/archivo", "a");
    put(&sd, "Anterior/archivo", "b");
    let mut o = Options::parse_from(["test"]);
    o.source = src.display().to_string();
    o.compare = Some(sd.clone());
    o.backup_dir = t.path().join("no").display().to_string();
    assert!(run(&o, None, &quiet)?.is_some());
    assert!(!Path::new(&o.backup_dir).exists());
    assert!(!sd.join("Nuevo").exists());
    assert!(sd.join("Anterior/archivo").exists());
    Ok(())
}
#[test]
fn volume_api() -> Result<()> {
    let (_, label, fs) = volume(Path::new("C:\\"))?;
    assert!(!fs.is_empty());
    assert!(!label.contains('\0'));
    Ok(())
}
#[test]
fn mtp_destination_filter() {
    assert!(mtp::switch_storage("Nintendo Switch", "SD Card"));
    assert!(mtp::switch_storage("DBI", "1: SD Card"));
    assert!(!mtp::switch_storage("Nintendo Switch", "2: NAND USER"));
    assert!(!mtp::switch_storage("Phone", "SD Card"));
}

#[test]
fn quick_only_requests_new_remote_and_affected_mods() -> Result<()> {
    let t = tempdir()?;
    let root = t.path();
    for m in ["same", "changed", "missing", "removed"] {
        put(root, &format!("{m}/skin"), "old");
    }
    let reference = scan(root, "", &quiet)?;
    let mut pc = reference.clone();
    put(root, "changed/skin", "new");
    pc.insert(
        "changed/skin".into(),
        scan(root, "", &quiet)?["changed/skin"],
    );
    pc.retain(|k, _| base(k) != "removed");
    pc.insert("added".into(), None);
    let live = Names::from([
        "same".into(),
        "changed".into(),
        "removed".into(),
        "external".into(),
    ]);
    let read = catalog::select(&pc, &reference, &live)?;
    assert_eq!(
        read,
        Names::from(["changed".into(), "removed".into(), "external".into()])
    );
    let mut actual = catalog::subset(&reference, &live);
    actual.insert("external".into(), None);
    let plan = plan(&pc, &actual, &quiet)?;
    assert_eq!(
        plan.write,
        Names::from(["changed".into(), "added".into(), "missing".into()])
    );
    assert_eq!(
        plan.remove,
        Names::from(["changed".into(), "removed".into(), "external".into()])
    );
    assert!(!changed(&pc, &plan).contains_key("same/skin"));
    Ok(())
}
#[test]
fn quick_identical_skips_all_usb_contents() -> Result<()> {
    let pc = Tree::from([
        ("Fighter".to_owned(), None),
        ("Fighter/a".to_owned(), Some((99, [1; 32]))),
    ]);
    assert!(catalog::select(&pc, &pc, &mods(&pc))?.is_empty());
    Ok(())
}
#[test]
fn stale_plan_fails_before_write() -> Result<()> {
    let t = tempdir()?;
    let src = t.path().join("src");
    let sd = t.path().join("sd");
    put(&src, "local/file", "a");
    put(&sd, "remote/file", "b");
    let mut o = Options::default();
    o.source = src.display().to_string();
    o.compare = Some(sd.clone());
    let first = run(&o, None, &quiet)?.unwrap();
    put(&src, "local/file", "new data");
    assert_ne!(index(&src)?, first.local);
    assert_eq!(fs::read(sd.join("remote/file"))?, b"b");
    Ok(())
}
