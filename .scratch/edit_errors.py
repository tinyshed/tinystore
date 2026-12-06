import sys
p = sys.argv[1]
s = open(p, encoding='utf-8').read()
def rep(old, new):
    global s
    if s.count(old) != 1:
        raise SystemExit(f"expected one of {old[:50]!r}: {s.count(old)}")
    s = s.replace(old, new)
rep("""	| 'outcome_unknown'
	| 'permission'""", """	| 'outcome_unknown'
	| 'lost'
	| 'permission'""")
rep("""/** A frame or a message that breaks the protocol; the connection ends with it. */""", """/**
 * A lease that ran out or was revoked at its maxHold while its function ran:
 * another holder may have run beside it. The function's work stands, and a
 * system that compares fences refused what came late.
 */
export class LostError extends TinystoreError {
	constructor(message: string, what?: What) {
		super('lost', message, what)
	}
}

/** A frame or a message that breaks the protocol; the connection ends with it. */""")
rep("""	outcome_unknown: OutcomeUnknownError,
	permission: PermissionDeniedError,""", """	outcome_unknown: OutcomeUnknownError,
	lost: LostError,
	permission: PermissionDeniedError,""")
open(p, 'w', encoding='utf-8', newline='\n').write(s)
print('ok')
