class Plugin:
    """Echo plugin fixture loaded by the benchmark daemon to verify plugin calls."""

    async def echo(self, value):
        """Return the echoed `value` tagged with this fixture's plugin name."""
        return {"plugin": "bench-echo-01", "value": value}
