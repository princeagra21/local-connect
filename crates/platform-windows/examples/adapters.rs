#![windows_subsystem = "windows"]
// Offline VM preflight. No sockets, input injection or clipboard access.
fn main() {
    let mut details = format!(
        "Local Connect network check\n\nUnlocked desktop: {} (check {})\n",
        lc_windows::unlocked(),
        lc_windows::session_check()
    );
    for item in lc_windows::networks() {
        details.push_str(&format!(
            "\n{} ({})\n{}/{}   •   {}\n",
            item.alias, item.kind, item.ip, item.prefix, item.profile
        ));
    }
    lc_windows::alert(&details);
}
