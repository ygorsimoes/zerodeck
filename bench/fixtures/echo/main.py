class Plugin:
    async def echo(self, value):
        return {"plugin": "bench-echo-01", "value": value}
