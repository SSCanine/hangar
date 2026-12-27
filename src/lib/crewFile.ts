// References are human-readable hints, never commands or paths to open automatically.
export function sharedReference(path:string,roots:{title:string;path:string}[]) {
  const clean=(p:string)=>p.replace(/\\/g,"/").replace(/\/+$/,"");
  const file=clean(path);
  for(const root of roots){
    const prefix=clean(root.path)+"/";
    if(!root.path||!file.toLowerCase().startsWith(prefix.toLowerCase()))continue;
    const rel=file.slice(prefix.length);
    if(!rel||/[:\x00-\x1f]/.test(rel)||rel.split("/").some(p=>!p||/^(?:\.|node_modules$|id_(?:rsa|ed25519)$|~\$)/i.test(p)))return null;
    return "Crew file in "+JSON.stringify(root.title)+" · "+rel;
  }
  return null;
}