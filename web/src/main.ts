import { mount } from 'svelte';
import App from './App.svelte';
import './app.css';
import { followTheme } from './theme';
const target = document.getElementById('app');
if (!target) throw new Error('missing app root');
// A page that opens on a terminal needs its engine, the largest part of all, before it knows
// the list of terminals. Whoever needs it then hears whether it failed.
if (location.pathname.startsWith('/t/')) import('./terminal').catch(() => {});
followTheme();
mount(App, { target });
