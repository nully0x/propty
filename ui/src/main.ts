import { mount } from 'svelte'
import '@fontsource/ibm-plex-sans/latin-400.css'
import '@fontsource/ibm-plex-sans/latin-500.css'
import '@fontsource/ibm-plex-sans/latin-600.css'
import '@fontsource/ibm-plex-sans/latin-700.css'
import '@fontsource/ibm-plex-mono/latin-400.css'
import './app.css'
import App from './App.svelte'
import { initTheme } from './lib/theme.svelte'

initTheme()

const app = mount(App, {
  target: document.getElementById('app')!,
})

export default app
