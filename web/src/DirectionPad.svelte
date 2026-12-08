<script lang="ts">
  import { directionPad, type Direction } from './direction-pad';
  interface Props { disabled:boolean; input:HTMLTextAreaElement|undefined; shift:()=>boolean; onkey:(key:Direction,shift:boolean)=>Promise<boolean> }
  let {disabled,input,shift,onkey}:Props=$props();
  let active=$state<Direction|null>(null),x=$state(0),y=$state(0);
  let pad=$state.raw<ReturnType<typeof directionPad>|null>(null);
  function bind(node:HTMLButtonElement):{destroy:()=>void}{
    const action=directionPad(node,{enabled:()=>!disabled,input:()=>input,shift,press:onkey,change:(d,dx,dy)=>{active=d;x=dx;y=dy;}});
    pad=action;return {destroy(){action.destroy();pad=null;}};
  }
  $effect(()=>{if(disabled)pad?.cancel();});
</script>
<button id="direction-pad" {disabled} use:bind class:active={active!==null} data-direction={active??''}
  aria-label="Direction pad: press and drag for arrow keys, hold to repeat. Arrow keys also work." title="Drag for arrow keys · hold to repeat">
  <svg width="22" height="22" viewBox="0 0 32 28" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" style:transform={`translate(${x}px,${y}px)`}>
    <path class:lit={active==='Up'} d="m13 7 3-3 3 3"/>
    <path class:lit={active==='Down'} d="m13 21 3 3 3-3"/>
    <path class:lit={active==='Left'} d="m8 11-3 3 3 3"/>
    <path class:lit={active==='Right'} d="m24 11 3 3-3 3"/>
  </svg>
</button>
<style>
  #direction-pad { display:grid; place-items:center; flex:0 0 44px; min-width:44px; height:34px; padding:0; touch-action:none; user-select:none; -webkit-user-select:none; -webkit-touch-callout:none; }
  #direction-pad.active { background:var(--accent-bg); box-shadow:inset 0 0 0 1px var(--work); }
  svg { pointer-events:none; }
  .active path { opacity:.35; }
  .active path.lit { opacity:1; color:var(--accent-fg); }
</style>
