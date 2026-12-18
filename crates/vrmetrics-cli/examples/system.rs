#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
#[cfg(windows)]
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--snapshot") {
        let snapshot = vrmetrics_ipc::read_snapshot().expect("Collector snapshot");
        for (name, source) in snapshot.sources {
            if let vrmetrics_ipc::Source::Ready(rows) = source {
                for s in rows {
                    eprintln!("{name} {:?} {:?}", s.tags, s.fields);
                }
            } else {
                eprintln!("{name}: {source:?}");
            }
        }
        return;
    }
    let mut collectors: Vec<_> = vrmetrics_cli::system_collectors()
        .into_iter()
        .map(|new| new())
        .collect();
    for c in &mut collectors {
        let _ = c.collect();
    }
    std::thread::sleep(std::time::Duration::from_secs(1));
    for c in &mut collectors {
        match c.collect() {
            Ok(rows) => {
                for s in rows {
                    eprintln!("{} {:?} {:?}", c.name(), s.tags, s.fields);
                }
            }
            Err(e) => eprintln!("{}: {e}", c.name()),
        }
    }
}
