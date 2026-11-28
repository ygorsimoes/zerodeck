class Plugin:
    async def echo(self, value):
        raise RuntimeError(f"intentional failure for {value!r}")
