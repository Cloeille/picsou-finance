"""Launch settings shared by the Camoufox sidecars."""

# How long a cursor move may last, in seconds, as `AsyncCamoufox(humanize=...)`: Camoufox's own
# default. `humanize=True` looks the same but is not: `True` is an int to Python, so Camoufox 0.4.11
# hands it to the browser as this duration, which answers "Value for key 'humanize:maxTime' is not
# a double" on every launch (#1206).
CURSOR_MAX_SECONDS = 1.5
