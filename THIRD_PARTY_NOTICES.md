# Third-party notices

Picture Browser is MIT licensed (see `LICENSE`). Portions of `src/registration`
are derived from the following MIT-licensed projects.

## UserChoiceLatestHash

`src/registration/codec.rs` and `src/registration/tables.rs` are a Rust port of
this project's hash codec and lookup tables.

- Source: https://github.com/cssxn/UserChoiceLatestHash
- Author: cssxn
- License: MIT

Also distributed within VLC, which adapted the same codec:
https://code.videolan.org/videolan/vlc (`modules/gui/qt/util/userchoice_latest_hash/`)
Copyright (c) 2026 cssxn, Vinit Rajpurohit (spidey889). MIT.

## VLC

The registry-side construction of the canonical hash input in
`src/registration/mod.rs` — the millisecond-precision timestamp taken from the
`ProgId` subkey, and the salt/field ordering selected by machine class — follows
VLC's implementation.

- Source: https://code.videolan.org/videolan/vlc
- File: `modules/gui/qt/util/win32_associations.cpp`
- Commit: 92a5de6709016bee79866582d3ba6bf331908b09
- Copyright (c) 2026 Vinit Rajpurohit (spidey889)
- License: MIT

The published reference vectors used in `codec_reference_vectors` come from
VLC's `modules/gui/qt/tests/test_userchoice_latest_hash.cpp`.

## Microsoft string constants

The hash input includes three constants that begin
`Copyright (C) Microsoft. All rights reserved {GUID}`. These are not reproduced
prose; they are the literal bytes Windows concatenates into the hash input, and
the hash is only correct if they match exactly. They are used here as functional
constants required to produce a value Windows accepts, and are not claimed as
original work.

## MIT license text

```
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

## UnRAR

CBR decompression uses the UnRAR library by Alexander Roshal, via the Rust
unrar and unrar_sys crates. The bundled UnRAR license follows.

     ******    *****   ******   UnRAR - free utility for RAR archives
     **   **  **   **  **   **  ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
     ******   *******  ******    License for use and distribution of
     **   **  **   **  **   **   ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
     **   **  **   **  **   **         FREE portable version
                                       ~~~~~~~~~~~~~~~~~~~~~

          The source code of UnRAR utility is freeware. This means:

       1. All copyrights to RAR and the utility UnRAR are exclusively
          owned by the author - Alexander Roshal.

       2. UnRAR source code may be used in any software to handle
          RAR archives without limitations free of charge, but cannot be
          used to develop RAR (WinRAR) compatible archiver and to
          re-create RAR compression algorithm, which is proprietary.
          Distribution of modified UnRAR source code in separate form
          or as a part of other software is permitted, provided that
          full text of this paragraph, starting from "UnRAR source code"
          words, is included in license, or in documentation if license
          is not available, and in source code comments of resulting package.

       3. The UnRAR utility may be freely distributed. It is allowed
          to distribute UnRAR inside of other software packages.

       4. THE RAR ARCHIVER AND THE UnRAR UTILITY ARE DISTRIBUTED "AS IS".
          NO WARRANTY OF ANY KIND IS EXPRESSED OR IMPLIED.  YOU USE AT
          YOUR OWN RISK. THE AUTHOR WILL NOT BE LIABLE FOR DATA LOSS,
          DAMAGES, LOSS OF PROFITS OR ANY OTHER KIND OF LOSS WHILE USING
          OR MISUSING THIS SOFTWARE.

       5. Installing and using the UnRAR utility signifies acceptance of
          these terms and conditions of the license.

       6. If you don't agree with terms of the license you must remove
          UnRAR files from your storage devices and cease to use the
          utility.

          Thank you for your interest in RAR and UnRAR.


                                                Alexander L. Roshal

## Fluent UI System Icons

The comic toolbar uses Microsoft Fluent UI System Icons (MIT), from
https://github.com/microsoft/fluentui-system-icons, version 1.1.348.
The full license is included in `src/app/icons/fluent/LICENSE`.
