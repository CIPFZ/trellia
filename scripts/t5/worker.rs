// Paired timing only. Block on stdin between batches. Only one worker runs at a time.
fn t5_worker(mut batch: impl FnMut()) {
    use std::io::Write;
    for command in std::io::stdin().lines() {
        match command.unwrap().as_str() {
            "warm" => {
                let start = std::time::Instant::now();
                while start.elapsed().as_secs() < 10 {
                    batch();
                }
                println!("warm_ns {}", start.elapsed().as_nanos());
            }
            "run" => batch(),
            _ => panic!("unexpected worker command"),
        }
        println!("T5_END");
        std::io::stdout().flush().unwrap();
    }
}
