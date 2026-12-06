import re
import sys

for path in sys.argv[1:]:
    t = open(path, encoding="utf-8").read()
    # ways.Must(metrics.Read(...)) and ways.Must(Read(...)) give a page: take its series
    t = re.sub(r"ways\.Must\(((?:metrics\.)?Read\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))\)", r"ways.Must(\1).Series", t)
    t = re.sub(r"ways\.Must\(((?:metrics\.)?Aggregate\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))\)", r"ways.Must(\1).Groups", t)
    open(path, "w", encoding="utf-8", newline="\n").write(t)
