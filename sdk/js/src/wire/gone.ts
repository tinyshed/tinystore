// Written by crates/protocol from protocol/gone.catalogue; `just protocol` writes it again.

/** A public name that left: the release that no longer has it, and what to write now. */
export interface Gone {
	readonly since: string
	readonly fix: string
}

/** The names that left, by who had them: `gone.limits.querySeries`. */
export const gone = {
	AggregatePage: {
		groups: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	ComparePage: {
		groups: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	EventsPage: {
		events: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	FilePage: {
		files: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	JobPage: {
		jobs: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	KvPage: {
		entries: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	LabelPage: {
		labels: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	NamePage: {
		names: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	RowPage: {
		rows: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	SeriesPage: {
		series: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	ValuePage: {
		values: {
			since: '0.16.0',
			fix: 'Read `page.items`.',
		},
	},
	limits: {
		decodedSamples: {
			since: '0.5.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		matchedSeries: {
			since: '0.5.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		fetchedBytes: {
			since: '0.5.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		outputSamples: {
			since: '0.5.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		outputBuckets: {
			since: '0.5.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		aggregateRows: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		countBytes: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		sessions: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		sessionBytes: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		filterRows: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		rowsBytes: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		querySeries: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		queryBytes: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		querySamples: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
		queryAnswer: {
			since: '0.14.0',
			fix: "Take the cut out: no bound of its own holds such a call, only the store's memory.",
		},
	},
} as const satisfies Record<string, Record<string, Gone>>

/** What an editor says of the names `AggregatePage` no longer has. */
export interface GoneAggregatePage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly groups: never
}

/** What an editor says of the names `ComparePage` no longer has. */
export interface GoneComparePage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly groups: never
}

/** What an editor says of the names `EventsPage` no longer has. */
export interface GoneEventsPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly events: never
}

/** What an editor says of the names `FilePage` no longer has. */
export interface GoneFilePage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly files: never
}

/** What an editor says of the names `JobPage` no longer has. */
export interface GoneJobPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly jobs: never
}

/** What an editor says of the names `KvPage` no longer has. */
export interface GoneKvPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly entries: never
}

/** What an editor says of the names `LabelPage` no longer has. */
export interface GoneLabelPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly labels: never
}

/** What an editor says of the names `NamePage` no longer has. */
export interface GoneNamePage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly names: never
}

/** What an editor says of the names `RowPage` no longer has. */
export interface GoneRowPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly rows: never
}

/** What an editor says of the names `SeriesPage` no longer has. */
export interface GoneSeriesPage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly series: never
}

/** What an editor says of the names `ValuePage` no longer has. */
export interface GoneValuePage {
	/** @deprecated gone since 0.16.0. Read `page.items`. */
	readonly values: never
}

/** What an editor says of the names `limits` no longer has. */
export interface GoneLimits {
	/** @deprecated gone since 0.5.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly decodedSamples: never
	/** @deprecated gone since 0.5.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly matchedSeries: never
	/** @deprecated gone since 0.5.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly fetchedBytes: never
	/** @deprecated gone since 0.5.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly outputSamples: never
	/** @deprecated gone since 0.5.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly outputBuckets: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly aggregateRows: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly countBytes: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly sessions: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly sessionBytes: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly filterRows: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly rowsBytes: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly querySeries: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly queryBytes: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly querySamples: never
	/** @deprecated gone since 0.14.0. Take the cut out: no bound of its own holds such a call, only the store's memory. */
	readonly queryAnswer: never
}
