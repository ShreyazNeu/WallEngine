#[path = "../platform-win/resources.rs"]
mod resources;

fn main() {
    resources::embed("WallEngine Settings");
}
