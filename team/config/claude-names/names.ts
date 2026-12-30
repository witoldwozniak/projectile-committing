/** `name` with the version of the model that it stands for: `Claude Lamp` and `claude-lamp-5-1` are "Claude Lamp 5.1". One that has
 * a version already stays, and so does whatever isn't clear, such as a name that the user gave. */
export function versioned(name: string, model: string | undefined): string {
	const [, family, version] = /(?:^|[./])claude-([a-z]+)-(\d+(?:-\d{1,2})?)(?:-\d{8})?(?:-v\d+)?(?:\[1m\]|@.*)?$/.exec(model ?? "") ?? []
	const [, brand, called, rest] = /^(Claude )?([A-Z][a-z]+)(?! ?\d)(.*)$/.exec(name) ?? []
	if (!family || !version || called?.toLowerCase() !== family) return name
	return `${brand ?? ""}${called} ${version.replace("-", ".")}${rest}`
}
