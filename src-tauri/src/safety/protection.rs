//! Content-type protection by name, without reading the file.
//!
//! Being inside a temporary folder and being old are not enough: virtual
//! disks, databases, credentials, sensitive configuration, executable code and
//! installers stay protected wherever they are found. The check looks at the
//! full name and at *every* extension segment (`x.dll.tmp` is protected), case
//! insensitively, plus well-known file names that carry secrets regardless of
//! extension. Attributes and locations are checked elsewhere; categories with a
//! specific, justified pattern (Windows thumbnail databases) opt out through
//! their rule, never through this list.

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ProtectionReason {
    VirtualDisk,
    Database,
    Credential,
    SensitiveConfig,
    Executable,
    NativeModule,
    Installer,
}

const VIRTUAL_DISKS: &[&str] = &[
    "vhd", "vhdx", "avhd", "avhdx", "vhds", "vmdk", "vdi", "qcow", "qcow2", "hdd", "vmcx", "vmrs",
    "vmgs", "vsv", "vmsn", "vmem", "nvram",
];
const DATABASES: &[&str] = &[
    "db",
    "db3",
    "sqlite",
    "sqlite3",
    "sqlitedb",
    "db-wal",
    "db-shm",
    "db-journal",
    "mdb",
    "accdb",
    "mdf",
    "ldf",
    "ndf",
    "edb",
    "sdf",
    "dbf",
    "frm",
    "ibd",
    "myd",
    "realm",
    "lmdb",
    "mdbx",
    "ldb",
    "jrs",
];
const CREDENTIALS: &[&str] = &[
    "pem",
    "key",
    "pfx",
    "p12",
    "pkcs12",
    "cer",
    "crt",
    "der",
    "p7b",
    "p7c",
    "p8",
    "csr",
    "jks",
    "keystore",
    "kdbx",
    "kdb",
    "gpg",
    "pgp",
    "asc",
    "ppk",
    "ovpn",
    "rdp",
    "cred",
    "credentials",
    "wallet",
    "token",
    "secret",
    "secrets",
    "pub",
];
const SENSITIVE_CONFIG: &[&str] = &[
    "config",
    "conf",
    "cfg",
    "ini",
    "env",
    "reg",
    "pol",
    "plist",
    "properties",
    "toml",
    "yaml",
    "yml",
    "settings",
    "xml-config",
];
const EXECUTABLES: &[&str] = &[
    "exe",
    "dll",
    "sys",
    "drv",
    "ocx",
    "cpl",
    "scr",
    "com",
    "efi",
    "mui",
    "winmd",
    "ax",
    "acm",
    "tlb",
    "pyd",
    "so",
    "dylib",
    "jar",
    "class",
    "ps1",
    "psm1",
    "psd1",
    "bat",
    "cmd",
    "vbs",
    "vbe",
    "js",
    "jse",
    "wsf",
    "wsh",
    "hta",
    "lnk",
    "url",
    "pif",
    "appref-ms",
    "application",
    "gadget",
    "msc",
    "sh",
];
const NATIVE_MODULES: &[&str] = &["node"];
const INSTALLERS: &[&str] = &[
    "msi",
    "msp",
    "msu",
    "mst",
    "msm",
    "msix",
    "msixbundle",
    "appx",
    "appxbundle",
    "appinstaller",
    "cab",
    "inf",
    "cat",
    "pkg",
    "deb",
    "rpm",
    "nupkg",
    "vsix",
    "whl",
    "iso",
    "img",
];
/// Whole names (lowercase) that hold secrets or configuration whatever their extension.
const SENSITIVE_NAMES: &[(&str, ProtectionReason)] = &[
    (".env", ProtectionReason::Credential),
    (".npmrc", ProtectionReason::Credential),
    (".yarnrc", ProtectionReason::Credential),
    (".pypirc", ProtectionReason::Credential),
    (".netrc", ProtectionReason::Credential),
    ("_netrc", ProtectionReason::Credential),
    (".git-credentials", ProtectionReason::Credential),
    (".dockercfg", ProtectionReason::Credential),
    ("credentials", ProtectionReason::Credential),
    ("credentials.json", ProtectionReason::Credential),
    ("secrets.json", ProtectionReason::Credential),
    ("client_secret.json", ProtectionReason::Credential),
    ("id_rsa", ProtectionReason::Credential),
    ("id_dsa", ProtectionReason::Credential),
    ("id_ecdsa", ProtectionReason::Credential),
    ("id_ed25519", ProtectionReason::Credential),
    ("known_hosts", ProtectionReason::Credential),
    ("authorized_keys", ProtectionReason::Credential),
    ("login data", ProtectionReason::Credential),
    ("cookies", ProtectionReason::Credential),
    ("logins.json", ProtectionReason::Credential),
    ("key3.db", ProtectionReason::Credential),
    ("key4.db", ProtectionReason::Credential),
    ("wallet.dat", ProtectionReason::Credential),
    ("web.config", ProtectionReason::SensitiveConfig),
    ("appsettings.json", ProtectionReason::SensitiveConfig),
    ("settings.json", ProtectionReason::SensitiveConfig),
    ("config.json", ProtectionReason::SensitiveConfig),
    (".gitconfig", ProtectionReason::SensitiveConfig),
    ("desktop.ini", ProtectionReason::SensitiveConfig),
];
/// Name fragments that mark keys or secrets (`server-private-key.txt`).
const SENSITIVE_FRAGMENTS: &[&str] = &[
    "private-key",
    "private_key",
    "privatekey",
    "secret",
    "password",
    "passwd",
];

/// `Some(reason)` when the name identifies something the generic categories
/// must never treat as disposable.
pub fn protection_for(name: &str) -> Option<ProtectionReason> {
    let lower = name.to_lowercase();
    if let Some((_, reason)) = SENSITIVE_NAMES
        .iter()
        .find(|(known, _)| lower == *known || lower.starts_with(&format!("{known}.")))
    {
        return Some(*reason);
    }
    if lower.starts_with(".env") {
        return Some(ProtectionReason::Credential);
    }
    if SENSITIVE_FRAGMENTS
        .iter()
        .any(|fragment| lower.contains(fragment))
    {
        return Some(ProtectionReason::Credential);
    }

    // Every segment after the stem counts: "a.vhdx.tmp" is still a virtual disk.
    // A leading dot starts a hidden name, not an extension.
    let body = lower.strip_prefix('.').unwrap_or(&lower);
    let extensions: Vec<&str> = body
        .split('.')
        .skip(1)
        .filter(|ext| !ext.is_empty())
        .collect();
    // Checked from the most to the least specific family.
    let families: [(&[&str], ProtectionReason); 7] = [
        (VIRTUAL_DISKS, ProtectionReason::VirtualDisk),
        (CREDENTIALS, ProtectionReason::Credential),
        (DATABASES, ProtectionReason::Database),
        (NATIVE_MODULES, ProtectionReason::NativeModule),
        (EXECUTABLES, ProtectionReason::Executable),
        (INSTALLERS, ProtectionReason::Installer),
        (SENSITIVE_CONFIG, ProtectionReason::SensitiveConfig),
    ];
    families.iter().find_map(|(list, reason)| {
        extensions
            .iter()
            .any(|ext| list.contains(ext))
            .then_some(*reason)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use ProtectionReason::*;

    #[test]
    fn virtual_disks_are_protected() {
        for name in [
            "swap.vhdx",
            "SWAP.VHDX",
            "disk.vhd",
            "vm.vmdk",
            "box.VDI",
            "a.vhdx.tmp",
            "x.qcow2",
        ] {
            assert_eq!(protection_for(name), Some(VirtualDisk), "{name}");
        }
    }

    #[test]
    fn executables_libraries_and_native_modules_are_protected() {
        for name in [
            "setup.EXE",
            "helper.dll",
            "x.dll.tmp",
            "driver.sys",
            "run.ps1",
            "a.bat",
            "lib.pyd",
        ] {
            assert_eq!(protection_for(name), Some(Executable), "{name}");
        }
        assert_eq!(
            protection_for(".78f127ffb2fffece-00000000.node"),
            Some(NativeModule)
        );
        assert_eq!(protection_for("addon.NODE"), Some(NativeModule));
    }

    #[test]
    fn installers_are_protected() {
        for name in [
            "product.msi",
            "patch.MSP",
            "kb.msu",
            "app.msix",
            "data1.cab",
            "driver.inf",
        ] {
            assert_eq!(protection_for(name), Some(Installer), "{name}");
        }
    }

    #[test]
    fn databases_credentials_and_configuration_are_protected() {
        for name in [
            "cache.db",
            "store.sqlite3",
            "x.db-wal",
            "mail.edb",
            "data.mdf",
        ] {
            assert_eq!(protection_for(name), Some(Database), "{name}");
        }
        for name in [
            "server.pem",
            "cert.PFX",
            "id_rsa",
            "id_ed25519.pub",
            ".npmrc",
            ".env.local",
            "key4.db",
            "Login Data",
            "my-private-key.txt",
            "passwords.txt",
            "vault.kdbx",
        ] {
            assert_eq!(protection_for(name), Some(Credential), "{name}");
        }
        for name in [
            "app.config",
            "settings.ini",
            "export.reg",
            "web.config",
            "appsettings.json",
        ] {
            assert_eq!(protection_for(name), Some(SensitiveConfig), "{name}");
        }
    }

    #[test]
    fn ordinary_temporary_files_are_not_protected() {
        for name in [
            "a.tmp",
            "~DF1234.TMP",
            "build.log",
            "trace.etl",
            "noext",
            ".hidden",
            "report.wer",
            "chrome_x.tmp",
        ] {
            assert_eq!(protection_for(name), None, "{name}");
        }
    }
}
