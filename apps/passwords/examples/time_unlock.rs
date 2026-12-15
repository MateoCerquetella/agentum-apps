//! How long a vault takes to open: `cargo run --release --example time_unlock -- FILE` (it asks
//! for nothing: give the password in $PW). Prints only the time.
fn main() {
    let path = std::env::args().nth(1).expect("FILE");
    let pw = std::env::var("PW").unwrap_or_default();
    let bytes = std::fs::read(&path).unwrap();
    let t = std::time::Instant::now();
    let ok =
        keepass::Database::parse(&bytes, keepass::DatabaseKey::new().with_password(&pw)).is_ok();
    println!("opened={ok} in {} ms", t.elapsed().as_millis());
}
