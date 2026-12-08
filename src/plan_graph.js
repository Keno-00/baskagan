// Planned work stays separate from the validated source model.
(() => {
    const key = path => String(path || '').replace(/\\/g, '/').replace(/^\/\/\?\//, '').replace(/\/$/, '');
    const same = (a,b) => key(a) === key(b) || (/^[A-Za-z]:/.test(key(a)) && key(a).toLowerCase() === key(b).toLowerCase());
    const aggregate = items => !items.length ? 'complete' : items.every(i=>i.implementation==='complete') ? 'complete' : items.every(i=>i.implementation==='empty') ? 'empty' : 'partial';
    function states(items) {
        const result=new Map();
        function state(item,seen=new Set()) {
            if(seen.has(item.id))return 'empty';
            const children=items.filter(i=>i.parent===item.id);
            if(!children.length)return item.implementation;
            return aggregate([{implementation:item.implementation},...children.map(c=>({implementation:state(c,new Set([...seen,item.id]))}))]);
        }
        for(const item of items)result.set(item.id,state(item));
        return result;
    }
    function folders(graph,root,items,focus=null) {
        const next=structuredClone(graph),status=states(items);
        const absolute=p=>key(root)+(p ? '/'+p.replace(/^\.\//,'') : '');
        const planNodes=new Map();
        for(const n of next.tree.nodes) {
            const matches=items.filter(i=>i.path && !i.parent && same(absolute(i.path),n.path));
            if(matches.length && !n.directory){n.implementation=aggregate(matches.map(i=>({implementation:status.get(i.id)})));n.plan=matches[0].id;for(const i of matches)planNodes.set(i.id,next.tree.nodes.indexOf(n));}
        }
        function add(path,label,parent,extra) {
            const siblings=next.tree.nodes.filter(n=>n.parent===parent).length;
            const anchor=next.tree.nodes[parent]?.position || [0,0,0];
            next.tree.nodes.push({path,label,directory:false,has_children:false,parent,position:[anchor[0]+(siblings%5-2)*150,anchor[1]+190+Math.floor(siblings/5)*90,0],planned:true,...extra});
            if(parent!==null)next.tree.nodes[parent].has_children=true;
            return next.tree.nodes.length-1;
        }
        function folder(path) {
            const found=next.tree.nodes.findIndex(n=>same(n.path,path));
            if(found>=0)return found;
            if(!key(path).startsWith(key(next.current)+'/'))return -1;
            const parent=folder(path.slice(0,path.lastIndexOf('/')));
            return parent<0?-1:add(path,path.slice(path.lastIndexOf('/')+1),parent,{directory:true,implementation:'empty'});
        }
        function itemNode(item) {
            if(planNodes.has(item.id))return planNodes.get(item.id);
            const parentItem=items.find(i=>i.id===item.parent);
            const path=item.path && !parentItem?absolute(item.path):'plan:'+item.id;
            const parent=parentItem?itemNode(parentItem):folder(item.path?path.slice(0,path.lastIndexOf('/')):key(root));
            if(parent<0)return -1;
            const index=add(path,item.name,parent,{plan:item.id,implementation:status.get(item.id)});
            planNodes.set(item.id,index);return index;
        }
        for(const item of items)itemNode(item);
        const current=next.tree.nodes.findIndex(n=>same(n.path,focus || next.current));
        if(current<0)return next;
        const included=new Set([current]);
        for(let pass=0;pass<(next.overview?2000:1);pass++) {
            const parents=new Set(included);let changed=false;
            for(const [i,n] of next.tree.nodes.entries())if(parents.has(n.parent) && !included.has(i)){included.add(i);changed=true;}
            if(!changed)break;
        }
        const indexes=[current,...[...included].filter(i=>i!==current)];
        next.current=next.tree.nodes[current].path;
        if(focus)next.parent=next.tree.nodes[next.tree.nodes[current].parent]?.path || null;
        next.tree.nodes=indexes.map(i=>({...next.tree.nodes[i],parent:i===current?null:indexes.indexOf(next.tree.nodes[i].parent)}));
        if(focus){const origin=next.tree.nodes[0].position;for(const n of next.tree.nodes)n.position=n.position.map((v,i)=>v-origin[i]);}
        return next;
    }
    function concepts(model,items) {
        const next=structuredClone(model),status=states(items);
        next.concepts ||= [];next.connections ||= [];
        if(!next.concepts.length && items.length)next.concepts.push({id:'planned:root:',name:'Project',description:'',parent:null,sources:[],planned:true,implementation:'empty'});
        const root=next.concepts.find(c=>!c.parent)?.id;
        for(const item of items) {
            const target=next.concepts.find(c=>c.id===item.concept);
            if(target){target.plan=item.id;target.implementation=status.get(item.id);}
            else next.concepts.push({id:'planned:'+item.id,name:item.name,description:'Planned work: '+item.goal,parent:item.parent?(items.find(i=>i.id===item.parent)?.concept || 'planned:'+item.parent):root,sources:[],plan:item.id,implementation:status.get(item.id),planned:true});
        }
        return next;
    }
    const api={key,same,aggregate,states,folders,concepts};
    if(typeof module!=='undefined')module.exports=api;
    else window.DadoPlanGraph=api;
})();
