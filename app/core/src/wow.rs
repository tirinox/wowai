//! Finding WoW flavors and (un)installing the addon.

use std::path::{Path, PathBuf};
use std::{env, fs, io};

pub const ADDON_NAME: &str = "WowAI";
/// Stage guard override, see `install_guard`.
pub const ALLOW_REAL_INSTALL_ENV: &str = "WOWAI_ALLOW_REAL_INSTALL";

pub fn default_install_dir() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\Program Files (x86)\World of Warcraft")
    } else {
        PathBuf::from("/Applications/World of Warcraft")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flavor {
    pub dir: PathBuf,
    /// e.g. `_anniversary_`
    pub folder: String,
    pub name: String,
    /// e.g. `2.5.6.70577`
    pub client_version: Option<String>,
    /// TOC suffix the client picks: `WowAI_<suffix>.toc`
    pub toc_suffix: &'static str,
}

/// (human name, toc suffix, product code in `.build.info`)
fn flavor_info(folder: &str) -> (String, &'static str, &'static str) {
    let (name, suffix, product) = match folder {
        "_anniversary_" => ("The Burning Crusade Anniversary", "TBC", "wow_anniversary"),
        "_forever_" => ("World of Warcraft Forever", "Camelot", "wowf"),
        "_classic_era_" => ("Classic Era", "Vanilla", "wow_classic_era"),
        "_classic_" => ("Classic", "Mists", "wow_classic"),
        "_retail_" => ("Retail", "Mainline", "wow"),
        _ => (folder, "Mainline", ""),
    };
    (name.to_string(), suffix, product)
}

pub fn find_flavors(install_dir: &Path) -> Vec<Flavor> {
    let build_info = fs::read_to_string(install_dir.join(".build.info")).unwrap_or_default();
    let Ok(rd) = fs::read_dir(install_dir) else { return vec![] };
    let mut out: Vec<Flavor> = rd
        .flatten()
        .filter_map(|e| {
            let folder = e.file_name().to_string_lossy().to_string();
            let dir = e.path();
            let looks_like_flavor = folder.len() > 2 && folder.starts_with('_') && folder.ends_with('_') && dir.is_dir();
            if !looks_like_flavor || !(dir.join("Interface").is_dir() || dir.join("WTF").is_dir() || find_app(&dir).is_some()) {
                return None;
            }
            let (name, toc_suffix, product) = flavor_info(&folder);
            let client_version = find_app(&dir)
                .and_then(|app| fs::read_to_string(app.join("Contents/Info.plist")).ok())
                .and_then(|plist| plist_string(&plist, "CFBundleVersion").or_else(|| plist_string(&plist, "CFBundleShortVersionString")))
                .or_else(|| build_info_version(&build_info, product));
            Some(Flavor { dir, folder, name, client_version, toc_suffix })
        })
        .collect();
    out.sort_by(|a, b| a.folder.cmp(&b.folder));
    out
}

fn find_app(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|x| x == "app"))
}

// ponytail: XML plists only (what Blizzard ships); binary plists → None, falls back to .build.info.
fn plist_string(plist: &str, key: &str) -> Option<String> {
    let after = &plist[plist.find(&format!("<key>{key}</key>"))?..];
    let start = after.find("<string>")? + "<string>".len();
    let end = after[start..].find("</string>")?;
    Some(after[start..start + end].trim().to_string()).filter(|s| !s.is_empty())
}

/// `.build.info`: pipe-separated, header row of `Name!TYPE:n`. Picks the row whose Product
/// matches the flavor; if products don't help, the only row when there's exactly one.
fn build_info_version(text: &str, product: &str) -> Option<String> {
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let header: Vec<&str> = lines.next()?.split('|').collect();
    let col = |name: &str| header.iter().position(|h| h.split('!').next() == Some(name));
    let (ver, prod) = (col("Version")?, col("Product"));
    let rows: Vec<Vec<&str>> = lines.map(|l| l.split('|').collect()).collect();
    let row = match prod {
        Some(p) if !product.is_empty() && rows.iter().any(|r| r.get(p) == Some(&product)) => {
            rows.iter().find(|r| r.get(p) == Some(&product))
        }
        _ if rows.len() == 1 => rows.first(),
        _ => None,
    }?;
    row.get(ver).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddonStatus {
    NotInstalled,
    Installed { version: String },
    /// Folder exists but no readable `## Version:` in any `WowAI*.toc`.
    Unknown,
}

fn addon_dir(flavor_dir: &Path) -> PathBuf {
    flavor_dir.join("Interface").join("AddOns").join(ADDON_NAME)
}

pub fn addon_status(flavor_dir: &Path) -> AddonStatus {
    let dir = addon_dir(flavor_dir);
    let Ok(rd) = fs::read_dir(&dir) else { return AddonStatus::NotInstalled };
    let mut tocs: Vec<PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            let n = p.file_name().unwrap_or_default().to_string_lossy();
            n.starts_with(ADDON_NAME) && n.ends_with(".toc")
        })
        .collect();
    tocs.sort();
    tocs.iter()
        .filter_map(|p| fs::read_to_string(p).ok())
        .find_map(|t| {
            t.lines().find_map(|l| l.trim().strip_prefix("## Version:").map(|v| v.trim().to_string()))
        })
        .filter(|v| !v.is_empty())
        .map_or(AddonStatus::Unknown, |version| AddonStatus::Installed { version })
}

/// STAGE GUARD (DESIGN.md "Ограничение этапа"): until the addon has been audited by hand,
/// nothing writes into the real game folder. Any target under the default install dir
/// (`/Applications/World of Warcraft` / `C:\Program Files (x86)\World of Warcraft`) is
/// refused unless `WOWAI_ALLOW_REAL_INSTALL` is set. Applies to install and uninstall, in
/// every build profile. Remove this function once the stage is over.
pub fn install_guard(flavor_dir: &Path) -> io::Result<()> {
    let real = default_install_dir();
    let real = real.canonicalize().unwrap_or(real);
    let target = flavor_dir.canonicalize().unwrap_or_else(|_| flavor_dir.to_path_buf());
    if target.starts_with(&real) && env::var_os(ALLOW_REAL_INSTALL_ENV).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!("refusing to touch {} (set {ALLOW_REAL_INSTALL_ENV}=1 to allow)", target.display()),
        ));
    }
    Ok(())
}

/// Copies `source_dir` (the `WowAI` addon folder) to `<flavor>/Interface/AddOns/WowAI`,
/// replacing an existing install. Copies into a temp sibling first so a failed copy
/// doesn't leave a half-installed addon.
pub fn install_addon(source_dir: &Path, flavor_dir: &Path) -> io::Result<()> {
    install_guard(flavor_dir)?;
    let dest = addon_dir(flavor_dir);
    let tmp = dest.with_file_name(format!(".{ADDON_NAME}.new"));
    if tmp.exists() {
        fs::remove_dir_all(&tmp)?;
    }
    copy_dir(source_dir, &tmp)?;
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(&tmp, &dest)
}

pub fn uninstall_addon(flavor_dir: &Path) -> io::Result<()> {
    install_guard(flavor_dir)?;
    match fs::remove_dir_all(addon_dir(flavor_dir)) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        r => r,
    }
}

fn copy_dir(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to)?;
    for e in fs::read_dir(from)? {
        let e = e?;
        let target = to.join(e.file_name());
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else {
            fs::copy(e.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verbatim copy of /Applications/World of Warcraft/.build.info (2026-11-03).
    const REAL_BUILD_INFO: &str = "Branch!STRING:0|Active!DEC:1|Build Key!HEX:16|CDN Key!HEX:16|Install Key!HEX:16|IM Size!DEC:4|CDN Path!STRING:0|CDN Hosts!STRING:0|CDN Servers!STRING:0|Tags!STRING:0|Armadillo!STRING:0|Last Activated!STRING:0|Version!STRING:0|KeyRing!HEX:16|Product!STRING:0
eu|1|68581f70e323e88b2c44c928ffce7cd8|aced69cc895b8fbb802f35e442ebe6fc|||tpr/wow|level3.blizzard.com|http://level3.blizzard.com/?maxhosts=8 https://level3.ssl.blizzard.com/?maxhosts=8&fallback=1|OSX x86_64 EU? acct-TUR? geoip-TR? enUS speech?:OSX x86_64 EU? acct-TUR? geoip-TR? enUS text?:OSX x86_64 EU? acct-TUR? geoip-TR? ruRU speech?:OSX x86_64 EU? acct-TUR? geoip-TR? ruRU text?|||2.5.6.70577||wow_anniversary
eu|1|7feb61f3c994bcb168526b8db521514a|aced69cc895b8fbb802f35e442ebe6fc|||tpr/wow|level3.blizzard.com|http://level3.blizzard.com/?maxhosts=8 https://level3.ssl.blizzard.com/?maxhosts=8&fallback=1|OSX x86_64 EU? acct-TUR? geoip-TR? ruRU speech?:OSX x86_64 EU? acct-TUR? geoip-TR? ruRU text?|||1.60.1.70707||wowf
";

    #[test]
    fn build_info() {
        assert_eq!(build_info_version(REAL_BUILD_INFO, "wow_anniversary").as_deref(), Some("2.5.6.70577"));
        assert_eq!(build_info_version(REAL_BUILD_INFO, "wowf").as_deref(), Some("1.60.1.70707"));
        assert_eq!(build_info_version(REAL_BUILD_INFO, "wow"), None); // two rows, no match
        let one: String = REAL_BUILD_INFO.lines().take(2).collect::<Vec<_>>().join("\n");
        assert_eq!(build_info_version(&one, "").as_deref(), Some("2.5.6.70577"));
        assert_eq!(build_info_version("", "wowf"), None);
    }

    #[test]
    fn plist() {
        let p = "<dict>\n\t<key>CFBundleShortVersionString</key>\n\t<string>2.5.6</string>\n\t<key>CFBundleVersion</key>\n\t<string>2.5.6.70577</string>";
        assert_eq!(plist_string(p, "CFBundleVersion").as_deref(), Some("2.5.6.70577"));
        assert_eq!(plist_string(p, "CFBundleShortVersionString").as_deref(), Some("2.5.6"));
        assert_eq!(plist_string(p, "Nope"), None);
    }

    #[test]
    fn flavors_in_fake_install() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        fs::write(root.join(".build.info"), REAL_BUILD_INFO).unwrap();
        fs::create_dir_all(root.join("_anniversary_/Interface/AddOns")).unwrap();
        fs::create_dir_all(root.join("_forever_/World of Warcraft.app/Contents")).unwrap();
        fs::write(
            root.join("_forever_/World of Warcraft.app/Contents/Info.plist"),
            "<key>CFBundleVersion</key><string>1.60.1.99999</string>",
        )
        .unwrap();
        fs::create_dir_all(root.join("_weird_/WTF")).unwrap();
        fs::create_dir_all(root.join("_empty_")).unwrap();
        fs::create_dir_all(root.join("Data")).unwrap();

        let f = find_flavors(root);
        let got: Vec<(&str, &str, Option<&str>)> =
            f.iter().map(|f| (f.folder.as_str(), f.toc_suffix, f.client_version.as_deref())).collect();
        assert_eq!(
            got,
            [
                ("_anniversary_", "TBC", Some("2.5.6.70577")), // from .build.info
                ("_forever_", "Camelot", Some("1.60.1.99999")), // plist wins
                ("_weird_", "Mainline", None),
            ]
        );
        assert_eq!(f[0].name, "The Burning Crusade Anniversary");
        assert!(find_flavors(&root.join("missing")).is_empty());
    }

    /// Read-only peek at the real install, if this machine has one. Never writes.
    #[test]
    fn real_install_read_only() {
        let real = default_install_dir();
        if !real.is_dir() {
            return;
        }
        for f in find_flavors(&real) {
            eprintln!("{} {:?} {:?} {:?}", f.folder, f.client_version, f.toc_suffix, addon_status(&f.dir));
            assert!(f.client_version.is_some(), "{}", f.folder);
        }
    }

    #[test]
    fn install_status_uninstall() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src/WowAI");
        fs::create_dir_all(src.join("media")).unwrap();
        fs::write(src.join("WowAI_TBC.toc"), "## Interface: 20506\n## Title: WowAI\n## Version: 0.1.0\nWowAI.lua\n").unwrap();
        fs::write(src.join("WowAI.lua"), "-- lua").unwrap();
        fs::write(src.join("media/x.tga"), "x").unwrap();
        let flavor = d.path().join("_anniversary_");
        fs::create_dir_all(&flavor).unwrap();

        assert_eq!(addon_status(&flavor), AddonStatus::NotInstalled);
        install_addon(&src, &flavor).unwrap();
        assert_eq!(addon_status(&flavor), AddonStatus::Installed { version: "0.1.0".into() });
        assert!(flavor.join("Interface/AddOns/WowAI/media/x.tga").is_file());

        // Reinstall replaces: stale files disappear.
        let stale = flavor.join("Interface/AddOns/WowAI/old.lua");
        fs::write(&stale, "").unwrap();
        install_addon(&src, &flavor).unwrap();
        assert!(!stale.exists());
        assert!(!flavor.join("Interface/AddOns/.WowAI.new").exists());

        fs::write(flavor.join("Interface/AddOns/WowAI/WowAI_TBC.toc"), "## Title: x\n").unwrap();
        assert_eq!(addon_status(&flavor), AddonStatus::Unknown);

        uninstall_addon(&flavor).unwrap();
        assert_eq!(addon_status(&flavor), AddonStatus::NotInstalled);
        uninstall_addon(&flavor).unwrap(); // idempotent
    }

    #[test]
    fn guard_refuses_real_install() {
        // Only the pure guard is exercised; install_addon is never pointed at the real folder.
        if env::var_os(ALLOW_REAL_INSTALL_ENV).is_some() {
            return;
        }
        let real = default_install_dir().join("_anniversary_");
        assert_eq!(install_guard(&real).unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert!(install_guard(&default_install_dir()).is_err());
        assert!(install_guard(&env::temp_dir()).is_ok());
    }
}
