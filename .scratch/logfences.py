import glob
import re
import sys

LINE = re.compile(r'^(\d{4}-\d\d-\d\d \d\d:\d\d:\d\d\.\d{3} [+-]\d\d:\d\d |\d\d:\d\d:\d\d\.\d{3} +)?(DEBUG|INFO|WARN|ERROR|EVENT)\S* ')
fix = '--fix' in sys.argv

for path in glob.glob('docs/**/*.md', recursive=True):
    if 'reference' in path.split('\\') or 'reference' in path.split('/'):
        continue
    lines = open(path, encoding='utf8').read().split('\n')
    changed = False
    i = 0
    while i < len(lines):
        opened = re.match(r'^```(\w*)(.*)$', lines[i])
        if not opened:
            i += 1
            continue
        j = i + 1
        while j < len(lines) and not lines[j].startswith('```'):
            j += 1
        body = lines[i + 1:j]
        logged = sum(1 for line in body if LINE.match(line))
        if logged and opened.group(1) != 'log':
            print(path, i + 1, opened.group(1) or '(none)', f'{logged}/{len(body)} lines')
            if fix and opened.group(1) in ('text', ''):
                lines[i] = '```log' + opened.group(2)
                changed = True
        i = j + 1
    if changed:
        open(path, 'w', encoding='utf8', newline='\n').write('\n'.join(lines))
