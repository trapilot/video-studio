fn main() {
    // Without this cargo does not notice a newly added migration file.
    println!("cargo:rerun-if-changed=migrations");
}
