#!/usr/bin/env python3
"""The licences of everything that's built into afk, for its releases: python3 licenses.py > THIRD-PARTY-LICENSES.txt"""
import json, os, subprocess
m = json.loads(subprocess.check_output(['cargo', 'metadata', '--format-version', '1', '--locked']))
print("afk is built with these. Each is under the licence named, whose text follows.\n")
for p in sorted(m['packages'], key=lambda p: p['name']):
    if p['name'] == 'afk': continue
    d = os.path.dirname(p['manifest_path'])
    print('=' * 78 + f"\n{p['name']} {p['version']} ({p['license']})\n{p['repository'] or ''}\n")
    for f in sorted(os.listdir(d)):
        if f.upper().startswith(('LICEN', 'COPYING', 'NOTICE', 'UNLICENSE')) and os.path.isfile(f'{d}/{f}'): print(open(f'{d}/{f}', encoding='utf-8', errors='replace').read())
print('=' * 78 + '\nxterm.js (MIT)\nhttps://github.com/xtermjs/xterm.js\n\n' + open('web/vendor/LICENSE').read())
