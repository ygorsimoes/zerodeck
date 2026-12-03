class Plugin:
    async def _main(self):
        pass

    async def _unload(self):
        pass

    async def echo(self, value="hi"):
        return {"value": value}
