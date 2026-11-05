// rust-i18n embeds locale files into the binary at build time,
// so cargo must rebuild the project when they change.
fn main() {
    println!("cargo:rerun-if-changed=locales");
}
