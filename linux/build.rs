//! Builds the icons into the program.

fn main() {
    glib_build_tools::compile_resources(&["data"], "data/app.gresource.xml", "app.gresource");
}
