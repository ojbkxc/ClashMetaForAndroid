// Entirely synthetic named labels and identifiers. Never import into main.mjs.
export const id = n => n.toString(16).padStart(32,"0");
export function projection({count=20,host="linux_desktop",global=false}={}) {
 const regionInfo=[["HK","香港"],["JP","日本"],["US","美国"],["TW","台湾"]];
 const rows=Array.from({length:count},(_,i)=>{
  const [region,place]=regionInfo[i%regionInfo.length];
  return {id:id(i+100),name:place+" 测试线路 "+(i+1)+(i===3?" · 很长的合成测试节点名称需要完整可读":""),kind:"leaf",
   protocol:["HY2","VLESS","AnyTLS"][i%3],region_ids:[region],
   latency:i%5===0?null:{ms:70+i%200,kind:i%2?"entrance":"website"}};
 });
 const caps=["proxy_catalog","profiles","purpose_routes","diagnostics","traffic_totals"];
 const diagnostics=[
  {kind:"engine",state:"verified"},{kind:"configuration",state:"verified"},
  {kind:"permission",state:"unknown"},{kind:"cleanup",state:"unknown"},
 ];
 if(host==="android_module"){caps.push("module_status");diagnostics.push({kind:"module",state:"unknown"});}
 if(host.endsWith("_desktop")){caps.push("system_proxy_status");diagnostics.push({kind:"system_proxy",state:"unavailable"});}
 const raw={version:1,host,access:"verified",stopped_clean:false,
  status:{version:1,token:{owner:id(1),profile:{profile:id(2),revision:"9"},generation:"3",state_version:"5"},
    state:"ready",mode:global?"global":"rule",capabilities:["set_mode","select_target"],write_pending:false},
  read_capabilities:caps,proxies:{regions:regionInfo.map(([id,label])=>({id,label})),rows,selected_id:rows[2]?.id??null},
  profiles:[{id:id(2),name:"合成订阅 A",plan:"演示套餐（测试）",validation:"valid",
      usage:{used:(120n*1024n**3n).toString(),total:(500n*1024n**3n).toString()}},
   {id:id(3),name:"合成订阅 B · 较长的配置名称用于响应式检查",plan:null,validation:"pending",usage:null}],
  diagnostics,traffic:{upload:"0",download:"123456789"}};
 if(!global)raw.routes=[
  {id:id(90),kind:"website",name:"示意网站 A",target:"美国 测试线路 3",state:"applied"},
  {id:id(91),kind:"application",name:"示意应用 B",target:null,state:"pending"},
  {id:id(92),kind:"website",name:"示意网站 C",target:"日本 测试线路 2",state:"reselect"},
 ];
 return raw;
}
export function stoppedProjection({clean=false}={}) {
 return {version:1,host:"linux_headless",access:"unknown",stopped_clean:clean,
  status:{version:1,token:{owner:id(1),profile:null,generation:"0",state_version:"1"},
   state:"stopped",mode:null,capabilities:[],write_pending:false},read_capabilities:[]};
}

// Synthetic active connection aggregate: independent dimensions, positive
// real-shaped values, no package ID, host string, IP or real node identity.
export function rankingProjection({zero=false,unknown=false}={}) {
 const raw=projection();
 raw.read_capabilities.push("active_traffic_ranking");
 raw.traffic_ranking={scope:"active",complete:false,
  applications:[
   {name:"合成应用 主要",upload:"18446744073709551615",download:"18446744073709551615"},
   {name:"合成应用 2",upload:"7340032",download:"8388608"},
   {name:null,upload:"2000000",download:"3000000"},
   {name:"合成应用 4",upload:"1000000",download:"1000000"},
   {name:"很长的合成应用名".repeat(9),upload:"1",download:"1"},
  ],
  websites:[{name:"合成网站 A",upload:"1024",download:"2048"}],
  nodes:[]};
 if(unknown)delete raw.traffic_ranking;
 else if(zero)raw.traffic_ranking={scope:"active",complete:true,applications:[{name:null,upload:"0",download:"0"}],websites:[],nodes:[]};
 return raw;
}
