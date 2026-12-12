//! `sqlx::migrate!` watches the files it embedded and not their directory, so a new migration would
//! not rebuild the crate without this.

fn main() {
    println!("cargo:rerun-if-changed=migrations");
}
