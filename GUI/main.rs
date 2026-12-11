fn main() -> metadata_collector::Result<()> {
    if metadata_collector::daemon_arg() {
        metadata_collector::daemon()
    } else {
        metadata_collector::graphical()
    }
}
