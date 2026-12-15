//! Writes a vault of made-up entries, for trying the app and for screenshots:
//! `cargo run --release --example demo_vault -- /tmp/demo.kdbx demo`
//! Its key derivation is KeePassXC's default kind (Argon2d, 64 MiB), so unlocking takes as long
//! as a real vault's.
use keepass::config::{DatabaseConfig, KdfConfig};
use keepass::db::{GroupMut, fields};
use keepass::{Database, DatabaseKey};

fn add(g: &mut GroupMut<'_>, title: &str, user: &str, url: &str, notes: &str) {
    let mut e = g.add_entry();
    e.set_unprotected(fields::TITLE, title);
    e.set_unprotected(fields::USERNAME, user);
    e.set_protected(
        fields::PASSWORD,
        format!("demo-{}-Xq7!", title.to_lowercase().replace(' ', "-")),
    );
    e.set_unprotected(fields::URL, url);
    e.set_unprotected(fields::NOTES, notes);
}

fn main() {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "demo.kdbx".into());
    let password = args.next().unwrap_or_else(|| "demo".into());
    let mut config = DatabaseConfig::default();
    config.kdf_config = KdfConfig::Argon2 {
        iterations: 10,
        memory: 64 * 1024 * 1024,
        parallelism: 2,
        version: argon2::Version::Version13,
    };
    let mut db = Database::with_config(config);
    {
        let mut root = db.root_mut();
        root.name = "Passwords".into();
        add(
            &mut root,
            "GitHub",
            "ada-lovelace",
            "https://github.com/login",
            "",
        );
        add(
            &mut root,
            "Google",
            "ada@example.com",
            "https://accounts.google.com",
            "Recovery phone is the old one.",
        );
        add(
            &mut root,
            "Fastmail",
            "ada@example.org",
            "https://app.fastmail.com",
            "",
        );
        add(
            &mut root,
            "Hetzner",
            "ada",
            "https://console.hetzner.cloud",
            "",
        );
        add(
            &mut root,
            "Spotify",
            "ada@example.com",
            "https://open.spotify.com",
            "",
        );
        add(
            &mut root,
            "Router",
            "admin",
            "http://192.168.1.1",
            "The one in the hallway.",
        );
        let mut bank = root.add_group();
        bank.name = "Money".into();
        add(
            &mut bank,
            "Northwind Bank",
            "ada.l",
            "https://online.northwind.example",
            "Card PIN isn't here.",
        );
        add(
            &mut bank,
            "Contoso Broker",
            "alovelace",
            "https://contoso.example/login",
            "",
        );
        let mut work = root.add_group();
        work.name = "Work".into();
        add(
            &mut work,
            "Jira",
            "ada@acme.example",
            "https://acme.atlassian.net",
            "",
        );
        add(
            &mut work,
            "AWS console",
            "ada",
            "https://acme.signin.aws.amazon.com/console",
            "Account 1234-5678-9012",
        );
        add(
            &mut work,
            "Figma",
            "ada@acme.example",
            "https://figma.com",
            "",
        );
    }
    db.save(
        &mut std::fs::File::create(&path).unwrap(),
        DatabaseKey::new().with_password(&password),
    )
    .unwrap();
    println!("wrote {path} (password: {password})");
}
