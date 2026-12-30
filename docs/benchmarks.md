# Measurements

Everything below the 2.0 part: Windows 11 Home build 26300, Core i5-11300H (8 logical processors), 16 GB RAM, x64 MSVC Rust 1.100.0. Measurements use synthetic inputs, except the comparison with WhatsApp Desktop. A MiB is 1,048,576 bytes.

## Velo 2.0 and 1.8.1 on Linux

30 December 2026. A cloud machine with 4 processors and 16 GB, Linux x86_64, no graphics card: the picture is drawn by the processor (Mesa lavapipe) at 2280 × 1408. Release builds, 1.8.1 against commit bf51d38 of 2.0. Four pairs, each with a new empty profile, the order turned around every time. Medians, with the lowest and highest in brackets. **These numbers compare the two versions with each other. They are not what a computer with a graphics card uses. The Windows ones are further down.**

| | 1.8.1 | 2.0 |
| --- | ---: | ---: |
| Start to first window | 209 ms (200–520) | 212 ms (200–255) |
| Processor time in 20 s, connecting screen | 64.6 s (64.2–64.8) | 18.7 s (18.6–19.0) |
| Processor time in 20 s, a chat open and nothing happening | 8.3 s (8.1–8.4) | 3.0 s (3.0–3.0) |
| Processor time in 20 s, background service | 0.01 s | 0.02 s |
| Memory of the window, connecting (PSS) | 183.5 MiB | 205.4 MiB |
| Memory of the window, a chat open (PSS) | 199.5 MiB | 223.6 MiB |
| Memory of the background service (PSS) | 21.6 MiB | 26.7 MiB |
| `velo` on disk | 71.4 MB | 74.7 MB |
| `velod` on disk | 37.3 MB | 40.2 MB |

- The seconds of processor time are added up over all processors, so 20 s can hold up to 80.
- **The window needs less work when nothing changes.** The connecting mark used to draw the whole window again on each refresh of the screen. It now moves in eight steps. The rest comes with GPUI Fast 0.1.25.
- **The window needs more memory here, 22 to 24 MiB.** About 12 MiB is a buffer as large as the window, with which the new GPUI Fast skips what is hidden. On a computer with a graphics card it is in graphics memory. About 9 MiB is program code that Linux keeps loaded and can drop.
- The service's 5 MiB are program code too. What it writes to memory itself is the same, 3.9 MiB.
- No service here had an account or a connection. Memory with a real history has to be measured on a real computer.

Single operations, three runs of `cargo test --release -p velo-gui --all-features -- --ignored --nocapture --test-threads=1 cost`:

| | 1.8.1 | 2.0 |
| --- | ---: | ---: |
| Filter 1,000 chats | 0.13–0.14 ms | 0.14–0.15 ms |
| Merge a page of 100 into 3,000 chats | 0.12–0.16 ms | 0.12–0.14 ms |
| Add a picture to a chat of 10,000 messages | 0.19–0.22 ms | 0.12–0.13 ms |
| Status page with 1,000 people, one frame | 0.40–0.41 ms | 0.43–0.47 ms |

### Long drafts (#118)

2.0 only, the message box alone, with a font for each script installed. The width changes 400 times by 8 pixels. A letter is typed 20 times at the end.

| Draft | Size | A resize step, median (95th percentile) | A letter, median |
| --- | ---: | ---: | ---: |
| Latin | 112 bytes | 0.3 ms (0.5) | 1.4 ms |
| Latin × 40 | 4.5 KB | 1.1 ms (1.4) | 4.4 ms |
| Latin and emoji × 40 | 5.3 KB | 1.7 ms (2.8) | 8.5 ms |
| Hindi × 40 | 8.5 KB | 1.7 ms (2.7) | 11.6 ms |
| Hindi, Latin and emoji × 40 | 10.3 KB | 1.9 ms (3.2) | 14.3 ms |

A screen at 60 Hz leaves 16.7 ms for everything. Resizing is far below that. Typing in one paragraph of 10 KB is close to it. [@agustux measured](https://github.com/Ruchin-Audichya/velo/issues/118) that typing Hindi without a Hindi font costs several times as much.

## Velo 2.0 and 1.8.1 on Windows

30 December 2026. The computer named at the top, 1920 × 1080 at 125%. The window alone, with made-up chats and hidden, built by `.github/workflows/review-build.yml` before the winter snow was added. 1.8.1 and 2.0 took turns. Medians, with the lowest and highest in brackets.

| | 1.8.1 | 2.0 |
|---|---|---|
| **A group chat, 5 runs each** | | |
| Reserved memory (private), MB | 93.4 (93.2–96.8) | 78.9 (78.9–79.0) |
| In RAM (working set), MB | 95.4 (95.1–109.0) | 104.1 (103.8–104.2) |
| Processor time over 30 s, ms | 250 (203–1484) | 172 (172–234) |
| Until the window exists, ms | 193 (186–603) | 130 (121–149) |
| **Photos, 3 runs each** | | |
| Reserved memory (private), MB | 95.4 (95.3–95.4) | 79.4 (79.4–79.5) |
| In RAM (working set), MB | 93.3 (93.1–93.6) | 100.8 (100.7–100.8) |
| Processor time over 30 s, ms | 250 (219–250) | 172 (156–188) |
| Until the window exists, ms | 185 (176–206) | 120 (119–122) |

The highest 1.8.1 group figures come from its first start ever on that computer. The background service, scrolling, animation and a real account are not in these numbers, and a window that exists has not drawn its first picture yet.

## Velo 1.8 and WhatsApp Desktop

Both apps running with a linked account and real history on the same laptop, on 29 December 2026. These replace the figures published for Velo 1.2 (about 136 MB against 1,053 MB). In all three readings Velo used less than a third of WhatsApp Desktop's private memory.

| Reading | Velo | WhatsApp 2.2649.103.0 | Velo's share |
| --- | ---: | ---: | ---: |
| 1. Velo 1.8.0. Both in the background, after longer use | 236.2 MB, 2 processes | 754.2 MB, 7 processes | 31% |
| 2. Velo 1.8.0. Both windows open, Velo's window restarted | 168.4 MB, 2 processes | 797.1 MB, 8 to 9 processes | 21% |
| 3. Velo 1.8.1. Both in the background, after longer use | 225.8 MB, 2 processes | 757.1 MB, 8 to 10 processes | 30% |

Each figure is the median of 10 samples, 30 seconds apart, of private bytes summed over the app and all its child processes. MB is 1,000,000 bytes. Samples ranged from 235.7 to 236.5 MB and 753.9 to 755.1 MB in the first reading, from 167.3 to 171.6 MB and 795.7 to 864.1 MB in the second, and from 225.3 to 229.3 MB and 757.0 to 872.6 MB in the third.

| Velo process | Reading 1 | Reading 2 | Reading 3 |
| --- | ---: | ---: | ---: |
| Window (velo.exe) | 193.6 MB | 124.6 MB | 197.5 MB |
| Background service (velod.exe) | 42.7 MB | 44.0 MB | 28.2 MB |

**Read these with care.**

- None of the readings is a controlled test, and WhatsApp was not restarted for any of them. The second flatters Velo: its window had been open for 6 minutes, while WhatsApp had been running for over 8 hours. WhatsApp was not measured freshly opened. Use the first and third for comparisons. In the first, Velo's window had been open for 65 minutes and its service for over a day. In the third, both had been running for 95 minutes and WhatsApp for 12 and a half hours.
- In the first and third readings Velo was minimised and WhatsApp's window was hidden. In the second, other windows covered both for most of the time.
- Private bytes include memory that Windows has compressed or paged out. Free RAM was low, 0.6 to 2.3 GiB. The part resident in RAM that belongs to each app alone (median private working set) was higher for Velo in the first reading, 34.6 against 19.6 MB, and lower in the second, 38.6 against 89.0 MB, and third, 25.8 against 46.5 MB.
- CPU time over the 270 seconds was 2.50 s for Velo and 0.58 s for WhatsApp in the first reading, 2.58 s and 2.70 s in the second, and 2.52 s and 8.99 s in the third. That is too uneven to support a claim of lower CPU use.
- Velo's window uses more memory than in 1.2, and more after an hour than after a fresh start. The cause has not been established.
- Readings 1 and 3 differ too little, in uncontrolled conditions, to say that 1.8.1 uses less memory than 1.8.0.
- Voice typing was not in use. It runs in a process of its own, which ends with the dictation. No such process appeared in any sample. [What it uses while you speak](voice-typing.md).
- It was not confirmed that both apps were linked to the same account, or that no call was in progress. Your numbers will vary with your history and media.

## Window memory and CPU

Four pairs of fresh test processes per scene. Each pair reverses the previous pair's order, beginning with d013c03. All runs are included. The two revisions bracket the invite and installer changes. The window fixture does not start the daemon or the OS link listener. It cannot measure the benefit of eliminating polling.

| Scene | Commit | Private MiB | Working set MiB | Peak working set MiB | Process CPU ms |
| --- | --- | ---: | ---: | ---: | ---: |
| Group | d013c03 | 96.60 | 106.43 | 110.30 | 891 |
| Group | 483fa1e | 96.51 | 106.45 | 110.28 | 773 |
| Photo sheet | d013c03 | 96.82 | 100.99 | 110.77 | 1,281 |
| Photo sheet | 483fa1e | 96.82 | 101.20 | 111.10 | 1,273 |

Each cell is a median at sample 12, about 12 seconds after launch. CPU is cumulative across threads, including initialization. In the group runs it ranged from 703 to 2,656 ms before and 734 to 1,938 ms after. Between samples 5 and 12 the CPU counter advanced by 0–15.625 ms in both versions. The results show similar memory use and too much variability for a CPU speedup claim. The photo sheet renders synthetic photo and video bubbles without network downloads. Neither scene measures full GPU memory.

An earlier five-pair comparison at sample 10 across the sticker and Status changes gave 96.68 to 96.55 MiB private and 106.35 to 106.25 MiB working set in the same group fixture. The earlier baseline was a development build, so use the named revisions above for reproduction.

### Reproduce

Build each revision in its own checkout. Use PowerShell 7.4 or later and save a copy of [measure-window.ps1](measure-window.ps1) outside the checkouts. Use the unit test executable printed by Cargo, never an installed client. Run from a shell without other VELO_REVIEW options. The script gives each process a fresh temporary profile, samples once a second, and stops just that child. Its logs stay under the temporary directory.

~~~powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
cargo test --locked --workspace --all-features --no-run -j 2
# Set $fixture to the absolute path of the velo-gui unit test executable.
./measure-window.ps1 -Fixture $fixture -Mode group | Export-Csv group.csv -Append
./measure-window.ps1 -Fixture $fixture -Mode photos | Export-Csv photos.csv -Append
~~~

The fixture uses the passive GPUI window, 1140 × 704 logical units, synthetic conversations, default font and no account. To repeat the two scenes, run all group pairs first and all photo pairs second. Use a separate output file per revision or keep distinct executable names.

## Link preview cache

Compare 258b2fb and afcc68f in crates/gui/src/app/link_pictures.rs. Five alternating fresh processes per revision, compiled with rustc -O. The isolated harness uses the same cache insertion and retry functions with an unused reference-counted byte vector in place of a retained image. Insert 10,000 distinct keys, each the letter d, a hyphen and a zero-padded 32-digit hexadecimal counter starting at zero. Mark each Waiting then Failed with gone set to true. Invoke retry after each 100. Sample GetProcessMemoryInfo PrivateUsage immediately before the loop and again with the cache still alive.

| Failed entries retained | Median private increase | Five increases in KiB |
| ---: | ---: | --- |
| 10,000 | 1,588 KiB | 1612, 1588, 1588, 1588, 1604 |
| 256 | 108 KiB | 100, 108, 108, 124, 100 |

That is a 93.2% smaller median increase for failed-entry bookkeeping. Successful images have a separate limit of 48. These numbers do not predict a percentage reduction for the whole application.

## Timeline allocations

On 483fa1e, run the same GUI test executable with the arguments below.

~~~powershell
& $fixture --ignored --nocapture frame_cost --test-threads=1
~~~

Taking the selected chat by shared reference and reading cached rows each allocated zero times for histories of 50, 500 and 5,000 messages. The by-value control made 153, 1,503 and 15,003 allocations respectively. Reusing the element IDs and parsed text of 20 visible rows also made zero allocations. These are specific cache operations, not the cost of painting a complete frame.

## Replay and database checks

On 483fa1e, a separate passive group run took 180 samples over 182.45 seconds. Private memory moved from 101,318,656 bytes at sample 12 to 101,167,104 at sample 180. CPU time advanced by 125 ms across that interval. This is a short idle observation.

The daemon bridge replay processes 75,703 synthetic messages across 1,032 chats with no network, media or account database. Each scenario ran in a fresh all-features debug test process with allocator instrumentation. The peaks below are requested Rust heap bytes. They exclude native allocators, mapped pages and GPU memory. They must not be added to the window measurements to estimate total RAM.

| Scenario | Peak bytes | Live bytes after bridge drop |
| --- | ---: | ---: |
| Attached | 29,769,746 | 62,729 |
| Groups | 14,918,717 | 62,739 |
| Read | 6,168,798 | 62,717 |
| Headless | 14,938,062 | 62,729 |

### Database latency

On cad99a8, launch the history_hydration_costs test executable with --ignored --exact history_hydration_costs --nocapture in 31 fresh processes. Discard the first warm-up run. For each operation sort the 30 measurements, average positions 15 and 16 for the median and use position 29 for nearest-rank p95. The synthetic store holds 30 chats × 50 messages plus 150 reactions.

| Operation | Median ms | p95 ms |
| --- | ---: | ---: |
| Materialize 1,650 events | 744.85 | 1,020.79 |
| Look up reactions per message | 215.53 | 270.41 |
| Look up reactions per chat | 8.87 | 11.62 |
| Read 30 pages separately | 44.41 | 54.54 |
| Batch the same pages | 39.88 | 50.40 |
| Attach with 8 rows per chat | 11.88 | 15.65 |

The fixture compares strategies in a fixed order within each debug process, so later reads may benefit from warm caches. The test checks equivalent page sizes and reaction counts. Timings exclude network and rendering. They do not measure a change between releases.

~~~powershell
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:VELO_MEMORY_REPORT = '1'
foreach ($case in 'attached','groups','read','headless') {
    cargo test --locked -p velo-daemon --lib --all-features -- --ignored --nocapture "account_scale_memory_$case" --test-threads=1
}
cargo test --locked -p velo-chat-store --all-features --test history_sync -- --ignored --nocapture history_hydration_costs
~~~

## Release downloads

The table compares bytes on GitHub for the same package type and architecture. Every download grew in 1.8.0 and again, by about 2%, in 1.8.1. These are compressed downloads, not installed size or RAM. To reproduce, compare the asset size fields for [1.7.2](https://github.com/Ruchin-Audichya/velo/releases/tag/v1.7.2), [1.8.0](https://github.com/Ruchin-Audichya/velo/releases/tag/v1.8.0) and [1.8.1](https://github.com/Ruchin-Audichya/velo/releases/tag/v1.8.1) using `gh release view TAG --json assets`.

| 1.8.0 file | 1.7.2 bytes | 1.8.0 bytes | 1.8.1 bytes | 1.8.1 since 1.7.2 |
| --- | ---: | ---: | ---: | ---: |
| Velo-1.8.0-macos-arm64.dmg | 43,452,486 | 47,482,490 | 48,561,497 | +11.8% |
| Velo-1.8.0-macos-arm64.zip | 40,599,200 | 43,730,653 | 44,747,474 | +10.2% |
| Velo-1.8.0-x64-portable.zip | 43,703,948 | 47,597,745 | 48,804,804 | +11.7% |
| Velo-Setup-1.8.0-x64.exe | 55,606,784 | 59,581,440 | 60,772,352 | +9.3% |
| velo-1.8.0-1-x86_64.pkg.tar.zst | 48,723,510 | 52,295,151 | 53,418,103 | +9.6% |
| velo-1.8.0-1.x86_64.rpm | 49,776,425 | 53,358,286 | 54,526,918 | +9.5% |
| velo-1.8.0-linux-x86_64.tar.gz | 49,832,456 | 53,428,571 | 54,606,751 | +9.6% |
| velo_1.8.0_amd64.deb | 41,287,054 | 44,468,768 | 45,373,452 | +9.9% |

## Limits

Cold and warm time to first interactive frame, sustained real chat activity, download throughput, battery use, active calls and multi-hour stability remain unverified. No controlled comparison was run against WhatsApp Desktop, and none at all against Velo 1.7.x, WhatsApp Web or other clients. For that comparison use the same test account, message and attachment set, scaling and power mode. Record all service, renderer and GPU processes separately, and report shared memory without counting it twice.
