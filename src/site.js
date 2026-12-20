({action,name,text,key})=>{
 const deep=name==='DeepSeek', dot=name==='Dot'
 const expected=deep?'chat.deepseek.com':dot?'chatgpt.com':'muse.ai'
 if(location.protocol!=='https:'||![expected,'www.'+expected].includes(location.hostname))return action==='status'?false:{error:'login'}
 const all=s=>[...document.querySelectorAll(s)].filter(el=>el.getClientRects().length)
 const editor=all('#prompt-textarea,textarea,[contenteditable=true]').at(-1)
 const login=all('a[href*="login"],button,[role=button]').some(el=>/^(log in|sign in|login|تسجيل الدخول|登录)$/i.test(el.innerText.trim()))
 const profile=all('[data-testid*=profile],[aria-label*="profile" i],[class*=avatar i],a[href*="/chat/s/"],a[href*="/c/"],[data-testid*=account]').length
 const authenticated=Boolean(editor&&!login&&(profile||(deep&&localStorage.getItem('userToken')?.length>10)))
 if(action==='status')return authenticated
 const answers=()=>all(dot?'[data-message-author-role=assistant]':deep?'.ds-markdown':'[data-message-author-role=assistant],.markdown,[data-role=assistant]').map(el=>el.innerText.trim())
 const busy=()=>all('[data-testid*=stop],[aria-label*="stop" i],[title*="stop" i],.ds-icon-button--loading,[aria-busy=true]').length
 if(action==='write'){
  if(!authenticated)return {error:'login'}
  if(busy())return {error:'site'}
  const state=window.__sawti={key,before:answers(),last:'',since:0}
  editor.focus()
  if(editor instanceof HTMLTextAreaElement){
   Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(editor,text)
   editor.dispatchEvent(new Event('input',{bubbles:true}))
  }else{
   document.execCommand('selectAll')
   document.execCommand('insertText',false,text)
  }
  setTimeout(()=>{
   if(window.__sawti!==state)return
   const send=all('[data-testid=send-button],button[type=submit],[aria-label*="send" i],[title*="send" i],button.send-button').at(-1)
     ||(deep&&all('div[role=button].ds-icon-button').filter(el=>editor.parentElement.parentElement.parentElement.contains(el)).at(-1))
   if(send&&send.getAttribute('aria-disabled')!=='true'&&!send.disabled)send.click()
   else state.error='site'
  },450)
  return {ok:true}
 }
 const s=window.__sawti
 if(!s||s.key!==key)return {}
 if(action==='cancel'){
  window.__sawti=null
  all('[data-testid*=stop],[aria-label*="stop" i]').at(-1)?.click()
  return {}
 }
 if(s.error)return {error:s.error}
 const list=answers(),a=list.at(-1)
 if(!a||busy()||list.length<=s.before.length){s.since=0;return {}}
 if(a!==s.last||!s.since){s.last=a;s.since=Date.now();return {}}
 if(Date.now()-s.since<4000)return {}
 window.__sawti=null
 return {answer:a}
}
