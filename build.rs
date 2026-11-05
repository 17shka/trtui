// rust-i18n встраивает файлы локалей в бинарник на этапе сборки, поэтому
// cargo должен пересобирать проект при их изменении.
fn main() {
    println!("cargo:rerun-if-changed=locales");
}
