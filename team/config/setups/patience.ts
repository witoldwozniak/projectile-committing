// How long something may take before it counts as failed. A test sets less.

export const patience = {
	/** The start of the plugin in a folder. After that the next call begins another one. */
	start_ms: 60_000,
	/** What Git is asked before it counts as only looking, all of it together. After that the user is asked. */
	git_ms: 1000,
}
