#![windows_subsystem = "windows"]

#[cfg(windows)]
#[global_allocator]
static MEMORY: orchard::win::patience::Patient = orchard::win::patience::Patient;

#[cfg(windows)]
fn main() {
    orchard::win::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Orchard runs on Windows. To see it elsewhere: cargo run --release --example preview");
}
