# Performance

What the plan aims for, and what was measured at the last look (January 2027, a
virtual machine with 4 cores and **no graphics card**, Qt 6.4, Wayland). Without
a graphics card, Mesa draws on the processor, which costs time and about 80 MB;
numbers in brackets are with `QT_QUICK_BACKEND=software`, without Mesa. Nobody
has measured it on a usual computer yet.

| What | Aim | Measured |
| ---- | --- | -------- |
| First picture after a start | 1 s | 0.4 to 0.5 s |
| Memory, connected | 100 MB without use, 180 MB in normal use | **265 MB** (187 MB) |
| Processor, connected and without use | 0.5 % | **3 %** (0.5 %); it is the blinking cursor |
| Changing the channel | 50 ms | 40 to 60 ms until the new messages are there |
| Showing a new message | 16 ms | **about 27 ms** of work, without the drawing, in the channel with 10,000 people |
| Search on the device, 1 million messages | 100 ms | 0.1 to 55 ms; **158 ms** for a frequent word of one person |
| Messages on the device | 1 million | 1 million |
| People in a channel | 10,000 | 10,000, also while looking for one of them |
| Networks | 10 | 10, with 50 channels each (400 MB) |

What is **bold** misses its aim. Memory is the one to work on.

## Measuring

The database, with as many messages as you want:

```sh
cargo run --release -p ferrix-storage --example measure 1000000
```

The app: start the release build with `--data` and `WAYLAND_DEBUG=1`. In what it
prints, `wl_keyboard.key` is a key that was pressed, and `wl_surface.attach` a
picture that is ready. `/proc/<pid>/smaps_rollup` has the memory.

## What to keep in mind

- A row of a list must be cheap. What is rarely seen, such as menus and buttons
  that appear with the mouse, belongs into a `Loader` (see `MessageRow.qml`).
- Rows that are hidden with a height of 0 are all made at once. Filter the model
  instead (see `Members.qml`).
- Searching for frequent words starts with the newest messages (see `search.rs`).
