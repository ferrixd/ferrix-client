//! Lists cameras and screens, and takes two seconds of one of them: `camera`
//! or the id of a screen. Writes the last picture as PPM.

use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use ferrix_video::{Taken, Taking, Watch, Watched, cameras, surfaces};

fn main() -> std::io::Result<()> {
    println!("{:#?}\n{:#?}", cameras(), surfaces());
    let Some(what) = std::env::args().nth(1) else { return Ok(()) };
    let (tell, taken) = channel();
    let tell = move |event| {
        let _ = tell.send(event);
    };
    let taking =
        if what == "camera" { Taking::camera(String::new(), tell) } else { Taking::screen(what, tell) };
    taking.rate(1500);
    let (show, watched) = channel();
    let watch = Watch::start(move |event| {
        let _ = show.send(event);
    });
    let (start, mut previews, mut frames, mut bytes) = (Instant::now(), 0, 0, 0);
    while start.elapsed() < Duration::from_secs(2) {
        match taken.recv_timeout(Duration::from_millis(100)) {
            Ok(Taken::Picture(_)) => previews += 1,
            Ok(Taken::Encoded { data, .. }) => {
                frames += 1;
                bytes += data.len();
                watch.frame(data, false);
            }
            Ok(Taken::Trouble(error)) => println!("{error}"),
            Err(_) => {}
        }
    }
    drop(watch);
    let (mut count, mut last) = (0, None);
    while let Ok(event) = watched.recv() {
        if let Watched::Picture(picture) = event {
            count += 1;
            last = Some(picture);
        }
    }
    println!("{previews} previews, {frames} frames, {bytes} bytes, {count} decoded");
    if let Some(picture) = last {
        let mut ppm = format!("P6 {} {} 255\n", picture.width, picture.height).into_bytes();
        ppm.extend(picture.rgbx.as_chunks::<4>().0.iter().flat_map(|pixel| &pixel[..3]));
        std::fs::write("picture.ppm", ppm)?;
    }
    Ok(())
}
