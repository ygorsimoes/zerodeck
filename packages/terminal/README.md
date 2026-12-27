# packages/terminal

Pure terminal dashboard state machine, data models, key decoding and ANSI/text renderer.
`caps: []`: hosts inject terminal size, keyboard/tick/resize events and loaded data; the
package decides what to render. See `package.blood` and the tests in this directory.
