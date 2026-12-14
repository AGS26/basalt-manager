# Third-party notices

## Basalt

Magma is an unofficial tool and is not affiliated with the Basalt project. It contains material derived from
[Basalt](https://github.com/jesdga95/basalt):

- `assets/basalt-256.png`: rendered from Basalt's honeycomb favicon (`serve/web/favicon.svg`, dark-theme variant), shown
  beside Basalt's name in the About tab. Magma's own icon uses the same colours.
- `tests/fixtures/serve-help.txt`, `tests/fixtures/engine-help.txt`: the output of `basalt serve --help` and
  `basalt --help` (v0.7.3), used as test data for flag detection.

Basalt is distributed under the following license:

```
MIT License

Copyright (c) 2026 Jesús Gulfo

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

## AppImage runtime

The AppImage for Linux begins with the runtime of the AppImage project (https://github.com/AppImage/type2-runtime, MIT license),
which is linked with libfuse (LGPL-2.1), squashfuse (BSD-2-Clause), zstd (BSD-3-Clause), zlib and musl (MIT). It only mounts the
file and starts the program in it.

## Rust crates

The application links several open-source Rust crates (eframe/egui, tray-icon, window-vibrancy, ureq, native-tls, rustls, ring, flate2, sha2, serde,
serde_json, dirs, rfd, png, pulldown-cmark, windows-sys, libc, ksni, zbus,
wayland-client, wayland-protocols, winresource). Their licenses (mostly MIT and/or Apache-2.0) can be
listed with `cargo license` or `cargo about`.
