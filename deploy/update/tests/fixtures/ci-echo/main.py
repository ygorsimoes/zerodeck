class Plugin:
    async def echo(self, value):
        return {"plugin": "CI Echo", "value": value}
