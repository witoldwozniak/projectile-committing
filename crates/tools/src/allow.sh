# Shows an `.envrc` to the user and lets them allow it. The folder is in $1. An agent can write that file, so everything in it that
# a terminal would carry out is shown as signs, and only the content that was shown is allowed.
(
	# The team's server keeps its data in a folder of its own. What the user allows belongs in theirs, where
	# team/config/setups/direnv.ts looks for it.
	case "${XDG_DATA_HOME-}" in "$HOME"/.local/share/projectile-committing/*) unset XDG_DATA_HOME ;; esac
	file="$1/.envrc"
	while :; do
		# Read once, so that what is shown is what is compared.
		shown=$(base64 <"$file") || exit
		content() { printf '%s\n' "$shown" | base64 -d; }
		odd=$(($(content | LC_ALL=C tr -d '\t\n -~' | wc -c)))
		printf '%s\n\n' "$file" | cat -v
		if [ "$odd" -gt 0 ]; then
			printf 'CAREFUL: %s bytes in this file are no plain text. A terminal could hide lines because of them.\n' "$odd"
			printf 'They stand here as signs such as ^M, ^[ or M-b. Letters with accents look like that too.\n\n'
		fi
		content | cat -v
		printf '\n\nThat was all of it (lines: %s). Scroll up when the first ones are out of sight.\n' "$(($(content | grep -c '')))"
		printf 'Allow this file? [y/N] '
		read -r answer || exit
		[ "$answer" = y ] || exit
		if [ "$(base64 <"$file")" = "$shown" ]; then
			direnv allow "$1" || exit
			if [ "$(base64 <"$file")" = "$shown" ]; then
				printf '\nAllowed. Agents get this with their next command:\n'
				# It says the names of the variables, not what they hold. What the file itself prints comes with it.
				(cd "$1" && direnv export json 2>&1 >/dev/null) | cat -v | sed 's|\^\[\[[0-9;]*m||g'
				exit
			fi
			direnv deny "$1"
		fi
		printf '\nThe file was changed since it was shown, so it is NOT allowed. This is how it is now:\n\n'
	done
)
