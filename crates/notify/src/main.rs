//! `xp-notifier`: the notification service. F ships the binary skeleton so the image and the
//! role exist; S1 adds `run` (the default), `healthcheck` and `alert`.

fn main() {
    let command = std::env::args().nth(1).unwrap_or_else(|| "run".to_string());
    eprintln!("xp-notifier: `{command}` is not available yet (Plan 7 S1 adds the service)");
    std::process::exit(2);
}
