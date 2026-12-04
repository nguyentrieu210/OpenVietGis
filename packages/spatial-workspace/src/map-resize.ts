/** One resize owner per map. Defer expensive GPU work to a bounded cadence.
 * A resize is not a user camera movement. Consumers can skip writes/queries. */
export function isLayoutResize(event:unknown):boolean{return !!event&&typeof event==='object'&&(event as {ovgLayoutResize?:boolean}).ovgLayoutResize===true}
export function observeMapSize(host:HTMLElement,map:{resize:(data?:unknown)=>unknown},onSettled?:()=>void){
 let frame=0,timer:ReturnType<typeof setTimeout>|undefined,settle:ReturnType<typeof setTimeout>|undefined,lastW=-1,lastH=-1,lastRun=0,closed=false;
 const flush=()=>{frame=0;if(closed)return;const w=host.clientWidth,h=host.clientHeight;if(!w||!h||(w===lastW&&h===lastH))return;lastW=w;lastH=h;lastRun=performance.now();map.resize({ovgLayoutResize:true});clearTimeout(settle);settle=setTimeout(()=>{if(!closed)onSettled?.()},160)};
 const schedule=()=>{if(closed||frame||timer!==undefined)return;const delay=Math.max(0,64-(performance.now()-lastRun));timer=setTimeout(()=>{timer=undefined;if(!closed)frame=requestAnimationFrame(flush)},delay)};
 const observer=new ResizeObserver(schedule);observer.observe(host);schedule();return()=>{closed=true;observer.disconnect();cancelAnimationFrame(frame);clearTimeout(timer);clearTimeout(settle)};
}
