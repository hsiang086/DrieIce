pub use drieice::core;
pub mod platform;

fn main() {
    let config = core::config::BrowserConfig::load();
    platform::macos::run(config);
}
