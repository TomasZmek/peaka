import '@fontsource-variable/inter';
import '@fontsource/space-grotesk/500.css';
import '@fontsource/space-grotesk/600.css';
import './app.css';
import { mount } from 'svelte';
import App from './App.svelte';
import { initI18n } from './lib/i18n.svelte';
import { registerSW } from './lib/offline.svelte';

registerSW();

// jazyk rozhraní se načte před prvním vykreslením (#216)
initI18n().finally(() => mount(App, { target: document.getElementById('app')! }));
