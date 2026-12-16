// SPDX-License-Identifier: GPL-3.0-only
//! Simulate a UI thread that forwards a stop request after a chosen number of hits.
use pulse_dex::{CancellationToken, Error, Hit, Job, Progress, Scope};
use std::{sync::mpsc::sync_channel, thread};

enum Event {
    Progress(Progress),
    Match(Hit),
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let usage = "job INPUT QUERY [MAX_HITS]";
    let path = args.next().ok_or(usage)?;
    let query = args.next().ok_or(usage)?;
    let limit = args
        .next()
        .map(|n| n.parse::<usize>())
        .transpose()?
        .unwrap_or(usize::MAX);
    let stop = CancellationToken::default();
    let token = stop.clone();
    let (send, events) = sync_channel(32);
    let progress = send.clone();
    let worker = thread::spawn(move || {
        Job::new(token, move |event| {
            let _ = progress.send(Event::Progress(event));
        })
        .search(path, Scope::Line, &query, |hit| {
            send.send(Event::Match(hit)).map_err(|_| Error::Cancelled)
        })
    });
    let mut count = 0;
    if limit == 0 {
        stop.cancel();
    }
    for event in events {
        match event {
            Event::Progress(p) => eprintln!("{} {}/{}", p.item, p.completed, p.total),
            Event::Match(hit) if count < limit => {
                println!("{} #{} {} line {}", hit.dex, hit.index, hit.class, hit.line);
                count += 1;
                if count == limit {
                    stop.cancel();
                }
            }
            Event::Match(_) => {}
        }
    }
    match worker.join().map_err(|_| "Worker failed")? {
        Err(Error::Cancelled) => eprintln!("Cancelled"),
        result => result?,
    }
    Ok(())
}
