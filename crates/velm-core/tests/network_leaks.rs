//! The Network page's readings leave nothing open. A file of its own: the other tests launch
//! tools on threads of their own process, and their pipes would count as left open here.

use velm_core::network::NetworkSampler;
use velm_core::sys;

#[test]
fn the_pages_readings_leave_nothing_open() {
    if std::env::var("VELM_SKIP_LIVE_TESTS").is_ok() {
        return;
    }
    // Every refresh asks the configuration daemon, the routing table and the Wi-Fi radio; none
    // of it may leave a descriptor or a socket behind in a Velm that runs for months.
    let open = || (0..4096).filter(|&fd| unsafe { libc::fcntl(fd, libc::F_GETFD) } != -1).count();
    let mut n = NetworkSampler::default();
    let mut t = sys::now();
    n.sample(t, true);
    let before = open();
    for _ in 0..30 {
        t += 11.0;
        n.sample(t, true);
    }
    for _ in 0..30 {
        t += 2.5;
        n.sample(t, true);
    }
    assert_eq!(open(), before, "descriptors left open by 60 passes of the page");
}
