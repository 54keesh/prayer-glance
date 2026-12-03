# shellcheck shell=bash
# tmux-powerline segment: next prayer and countdown, e.g. "Asr in 01:23".
# Copy to tmux-powerline/segments/prayer_glance.sh and add "prayer_glance" to a theme.

run_segment() {
	local output
	output=$(prayer-glance next 2>/dev/null) || return 1
	echo "${output}"
	return 0
}
