import { mount } from 'svelte';
import App from './App.svelte';
import './app.css';
import { followTheme } from './theme';
const target = document.getElementById('app');
if (!target) throw new Error('missing app root');
followTheme();
mount(App, { target });
