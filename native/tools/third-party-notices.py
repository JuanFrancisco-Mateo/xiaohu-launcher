"""Writes native/THIRD-PARTY-NOTICES.md: the notices of others that have to go with the programs.

    python -I tools/third-party-notices.py        (from the folder native; the packages have to be in cargo's folder already)

What comes with the sources is read where it lies, so that no text is typed twice; the packages are those Cargo.lock names, each with the licence
file it came with. Where a package may be taken under one of several licences, the MIT licence is the one taken. Nothing is fetched.
"""
import glob
import os
import re
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, 'THIRD-PARTY-NOTICES.md')
CARGO = os.environ.get('CARGO_HOME') or os.path.join(os.path.expanduser('~'), '.cargo')

MIT = '''Permission is hereby granted, free of charge, to any person obtaining a copy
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
SOFTWARE.'''


def read(*path):
    with open(os.path.join(ROOT, *path), encoding='utf-8-sig') as f:
        return f.read().replace('\r\n', '\n')


def said_in(first, *path):
    """The licence in the head of a source: the comment that begins with the line that has `first`."""
    lines = read(*path).split('\n')
    at = next(i for i, line in enumerate(lines) if first in line)
    text = []
    for line in lines[at:]:
        found = re.match(r'\s*//!? ?(.*)$', line)
        if not found:
            break
        text.append(found[1].rstrip())
    return '\n'.join(text).strip()


# Under one of these a package's file is taken, the first there is.
TAKEN = ['license-mit', 'license', 'license.txt', 'license.md', 'license_a2', 'license-apache']
# Only in a build for measuring (feature `tracy`), which goes to nobody.
MEASURING = re.compile(r'^(tracy-|loom$|generator$|scoped-tls$|windows_|windows-targets$)')
# Packages that come without a file of their own: what they say in their sources or their description.
WITHOUT = {
    'iced-x86': 'Copyright (C) 2018-present iced project and contributors\n\n' + MIT,
    'valuable': 'Copyright (c) the valuable contributors (github.com/tokio-rs/valuable)\n\n' + MIT,
}
# Files that come beside it for parts of others in the package.
BESIDE = {
    'fast-bcpack': ['THIRD_PARTY_NOTICES.md', 'LICENSE-bcdec', 'LICENSE-gta6x'],
    'libmimalloc-sys': ['c_src/mimalloc/v3/LICENSE'],
    'unicode-ident': ['LICENSE-UNICODE'],
}


def packages():
    """Every text once, with the packages it is for."""
    texts, order = {}, []
    for block in read('Cargo.lock').split('[[package]]')[1:]:
        if 'source = ' not in block:
            continue
        name, version = (re.search(rf'^{key} = "(.*)"', block, re.M)[1] for key in ('name', 'version'))
        if MEASURING.match(name):
            continue
        at = glob.glob(os.path.join(CARGO, 'registry', 'src', '*', f'{name}-{version}'))
        if not at:
            sys.exit(f'{name} {version} is not in cargo\'s folder')
        files = {f.lower(): f for f in os.listdir(at[0])}
        own = next((files[f] for f in TAKEN if f in files), None)
        found = [WITHOUT[name]] if name in WITHOUT else []
        if own is None and not found:
            sys.exit(f'{name} {version} has no licence file that is known here')
        for file in ([own] if not found else []) + BESIDE.get(name, []):
            with open(os.path.join(at[0], file), encoding='utf-8-sig') as f:
                found.append(f.read().replace('\r\n', '\n').strip())
        for text in found:
            key = ' '.join(text.split())
            if key not in texts:
                texts[key] = (text, [])
                order.append(key)
            if f'{name} {version}' not in texts[key][1]:
                texts[key][1].append(f'{name} {version}')
    return [texts[key] for key in order]


def section(title, about, text):
    # (A text may have a fence of its own.)
    return f'## {title}\n\n{about}\n\n````text\n{text.strip()}\n````\n'


def main():
    amd = 'crates/xiaohu-native-pc/shaders/'
    parts = [
        '# Third-party notices\n\nWritten by `tools/third-party-notices.py`. Who made what, and from where, is in [NOTICE.md](NOTICE.md) and\n[CREDITS.md](CREDITS.md).\n',
        '''## The whole program: GNU General Public License, version 3

The sources of Xiaohu Native are under the GPL, version 3 or later ([LICENSE](LICENSE)), but for the folder `truekeys/`: TrueKeys by FiveNine is
under **version 3 only**. It is part of the program, so **the finished programs are given out under the GPL, version 3 only**. Its own notices
(pictures by Kenney, letters after DejaVu Sans Bold, the editor by ClearW0lf) are in [truekeys/THIRD-PARTY.md](truekeys/THIRD-PARTY.md), and a
package has to have that page, `truekeys/LICENSE` and `truekeys/assets/kenney/License.txt` with it. The sources that belong to a package are the
commit its version names.
''',
        section('libdeflate 1.27 (MIT)', 'Unpacking of the game\'s files: `third-party/libdeflate-1.27`, unchanged.', read('third-party/libdeflate-1.27/COPYING')),
        section('Opus 1.5.2 (BSD, three clauses)', 'Sound: `third-party/opus-1.5.2`, unchanged; its authors are in `AUTHORS` there.', read('third-party/opus-1.5.2/COPYING')),
        section('AMD addrlib, from Mesa (MIT)', 'How textures lie in memory: `crates/xiaohu-native-formats/src/texture.rs`.', said_in('Copyright (C) 2007-2026 Advanced Micro Devices', 'crates/xiaohu-native-formats/src/texture.rs')),
        section('AMD FidelityFX CAS (MIT)', f'A sharpener: `{amd}cas.hlsl`.', said_in('Copyright (c)', amd + 'cas.hlsl')),
        section('AMD FidelityFX RCAS (MIT)', f'A sharpener: `{amd}rcas.hlsl`.', said_in('Copyright (c)', amd + 'rcas.hlsl')),
        section('AMD Anti-Lag 2 (MIT)', 'The interface to the driver, after the header `ffx_antilag2_dx12.h`: `crates/xiaohu-native-pc/src/render/antilag.rs`.', said_in('Copyright (c) 2024 Advanced Micro Devices', 'crates/xiaohu-native-pc/src/render/antilag.rs')),
        section('NVIDIA Image Scaling SDK 1.0.3 (MIT)', f'The sharpener "NIS": `{amd}nis/`, unchanged.', read(amd + 'nis/LICENSE.txt')),
        section('Tables of the console\'s shader instructions, after ACO in Mesa (MIT)', 'The numbers of the instructions: `crates/xiaohu-native-shader/src/gfx10/opcodes.rs`.', said_in('Copyright (c) 2018 Valve Corporation', 'crates/xiaohu-native-shader/src/gfx10/opcodes.rs') + ('' if 'Permission is hereby' in said_in('Copyright (c) 2018 Valve Corporation', 'crates/xiaohu-native-shader/src/gfx10/opcodes.rs') else '\n\n' + MIT)),
        section('BCPack: constants and reconstruction for BC2 (MIT)', 'Textures: `crates/xiaohu-native-formats/src/bcpack_bc2_tables.rs` and the reconstruction of BC2, adapted from revision\n`d049001ab9a906588f47868277b77e9a00e27053` of a project of theirs.', 'Copyright (c) 2026 Xbox2Windows contributors\n\n' + MIT),
        section('Achievements (MIT)', 'Reading the game\'s achievements, the entries of the pause menu, the page\'s layout and its button pictures: `crates/xiaohu-native-pc/src/achievements.rs`,\n`achievements/`, `panels/awards_glyphs.rs`. The pictures of the achievements themselves are not under this licence and are in no package.', 'Copyright (c) 2026 SumoNoir\n\n' + MIT),
        section('The map\'s cursor on wide pictures (MIT)', '`crates/xiaohu-native-pc/src/engine/map_cursor.rs`.', 'Copyright (c) 2026 PicaroDL\n\n' + MIT),
        '''## FFmpeg (LGPL, version 2.1 or later)

The reading of the console's sound format, `crates/xiaohu-native-formats/src/xma.rs` and `xma/tables.rs`, follows FFmpeg's `wmaprodec.c` and
`wmaprodata.h`. As section 3 of that licence allows, it is used here under the GNU General Public License; the files say so in their heads.
''',
        '## Packages from crates.io\n\nEach text once, with the packages it goes with. Some of them only take part in the making of the program.\n',
    ]
    for text, names in packages():
        parts.append(f'### {", ".join(names)}\n\n````text\n{text}\n````\n')
    with open(OUT, 'w', encoding='utf-8', newline='\n') as f:
        f.write('\n'.join(parts))
    print(f'{OUT}: {len(parts)} parts')


main()
