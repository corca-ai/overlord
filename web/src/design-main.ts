import './app.css';
import './design.css';
import { mount } from 'svelte';
import DesignAtlas from './DesignAtlas.svelte';

const target = document.getElementById('app');
if (target) mount(DesignAtlas, { target });
