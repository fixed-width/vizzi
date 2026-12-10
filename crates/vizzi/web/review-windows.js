import { validateDocumentWindow } from "./windows.js";

export function validateReviewWindow(binding, body) {
  const {token,comparison,side}=binding.review,source=binding.source;
  if(body?.schema!==1 || body.token!==token || body.comparison!==comparison || body.side!==side)throw new Error("Mismatched review window");
  validateDocumentWindow(source,body.window);
  return body.window;
}

export function createReviewWindowReader({transport,onWindow=()=>{},onError=()=>{}}) {
  let binding,current,fetch,clearFailure,fragment;
  async function prepare(view,query,options={}) {
    if(!view.source)return null;
    const {token,side}=view.review;
    const parameters=new URLSearchParams(Object.entries({...query,file:view.source.id,side,version:view.source.version}).filter(([key,value])=>value!=null && !["snapshot","previous_snapshot"].includes(key)));
    const body=await transport(`/api/comparisons/${encodeURIComponent(token)}/window?${parameters}`,options);
    return validateReviewWindow(view,body);
  }
  function reset() {
    fetch?.abort();fetch=undefined;
    if(typeof clearFailure==="function")clearFailure();
    clearFailure=undefined;
    fragment=false;
  }
  async function request(query,intent) {
    reset();
    const view=binding,token=current={},abort=fetch=new AbortController();
    fragment=intent?.fragment;
    try {const window=await prepare(view,query,{signal:abort.signal});if(token!==current)return false;onWindow(window,query,intent);return true;}
    catch(error){
      if(token===current)clearFailure=onError(error,()=>token===current && request(query,intent),view.review);
      return false;
    }
    finally {if(token===current)fetch=undefined;}
  }
  return {
    prepare,request,
    activate(view,{layoutOnly=false}={}) {
      if(layoutOnly && view===binding && fragment && (fetch || clearFailure))return false;
      reset();binding=view;current={};
    },
  };
}
