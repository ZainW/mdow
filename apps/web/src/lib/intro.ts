/**
 * Runs in the `<head>`. The landing intro plays once per session: `data-intro-seen` turns its
 * animations off, on a later load and after it has played, so going back home doesn't replay it.
 */
export const INTRO_SCRIPT = `(function(){try{var d=document.documentElement;if(sessionStorage.getItem('mdow-intro-seen'))d.dataset.introSeen='';else sessionStorage.setItem('mdow-intro-seen','1');document.addEventListener('animationend',function(e){if(e.animationName==='hero-settle'||e.animationName==='intro-fade')d.dataset.introSeen=''})}catch(e){}})()`
