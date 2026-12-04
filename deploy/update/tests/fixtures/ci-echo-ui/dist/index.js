// Browser E2E fixture: a real ESM plugin bundle that renders a panel and calls its Python backend
// through the loader's WebSocket router. It is installed unmodified by the same paths a published
// plugin uses, so the smoke exercises packaging, discovery, IPC and rendering together.
export default function definePlugin() {
  const React = globalThis.SP_REACT;

  function EchoPanel() {
    const [text, setText] = React.useState('pending');
    React.useEffect(() => {
      globalThis.DeckyBackend.call('loader/call_plugin_method', 'CI Echo UI', 'echo', 'hello')
        .then((reply) => setText(JSON.stringify(reply)))
        .catch((error) => setText(`error: ${error.message}`));
    }, []);
    return React.createElement('div', { 'data-testid': 'ci-echo-result' }, text);
  }

  return { name: 'CI Echo UI', content: React.createElement(EchoPanel) };
}
