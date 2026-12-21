struct Params {
    eye: vec4<f32>, look_at: vec4<f32>, up: vec4<f32>,
    sun: vec4<f32>, settings: vec4<f32>,
}
struct Primitive { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, color: vec4<f32> }
@group(0) @binding(0) var<uniform> p: Params;
@group(0) @binding(1) var<storage, read> shapes: array<Primitive>;
@group(0) @binding(2) var<storage, read_write> beauty: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read_write> albedo: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read_write> normals: array<vec4<f32>>;

fn random(seed: ptr<function,u32>) -> f32 {
    *seed = *seed * 747796405u + 2891336453u;
    let word = ((*seed >> ((*seed >> 28u) + 4u)) ^ *seed) * 277803737u;
    return f32((word >> 22u) ^ word) / 4294967295.0;
}
struct Hit { t: f32, n: vec3<f32>, color: vec4<f32> }
fn intersect(o: vec3<f32>, d: vec3<f32>) -> Hit {
    var hit = Hit(1e20, vec3<f32>(0.), vec4<f32>(0.));
    for (var i=0u; i<u32(p.settings.w); i++) {
        let s=shapes[i];
        var t=1e20;
        var n=vec3<f32>(0.);
        if s.a.w > 0. {
            let oc=o-s.a.xyz;
            let b=dot(oc,d);
            let disc=b*b-dot(oc,oc)+s.a.w*s.a.w;
            if disc>0. {
                t=-b-sqrt(disc);
                if t<0.001 { t=-b+sqrt(disc); }
                n=normalize(o+t*d-s.a.xyz);
            }
        } else {
            let e1=s.b.xyz-s.a.xyz;
            let e2=s.c.xyz-s.a.xyz;
            let h=cross(d,e2);
            let det=dot(e1,h);
            if abs(det)>0.000001 {
                let inv=1./det;
                let q=o-s.a.xyz;
                let u=inv*dot(q,h);
                let r=cross(q,e1);
                let v=inv*dot(d,r);
                if u>=0. && v>=0. && u+v<=1. {
                    t=inv*dot(e2,r);
                    n=normalize(cross(e1,e2));
                }
            }
        }
        if t>0.001 && t<hit.t { hit=Hit(t,n,s.color); }
    }
    return hit;
}
fn diffuse_dir(n: vec3<f32>, seed: ptr<function,u32>) -> vec3<f32> {
    let u=random(seed);
    let phi=6.2831853*random(seed);
    let helper=select(vec3<f32>(0.,1.,0.),vec3<f32>(1.,0.,0.),abs(n.y)>0.9);
    let tangent=normalize(cross(helper,n));
    let bitangent=cross(n,tangent);
    return normalize(tangent*(sqrt(u)*cos(phi))+bitangent*(sqrt(u)*sin(phi))+n*sqrt(1.-u));
}
@compute @workgroup_size(8,8)
fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    let w=u32(p.settings.x); let h=u32(p.settings.y);
    if id.x>=w || id.y>=h { return; }
    let idx=id.y*w+id.x;
    var seed=idx+1u;
    let forward=normalize(p.look_at.xyz-p.eye.xyz);
    let right=normalize(cross(forward,p.up.xyz));
    let up=cross(right,forward);
    var sum=vec3<f32>(0.);
    var base=vec3<f32>(0.);
    var norm=vec3<f32>(0.);
    for (var sample=0u; sample<u32(p.settings.z); sample++) {
        let x=((f32(id.x)+random(&seed))/f32(w)*2.-1.)*f32(w)/f32(h)*p.eye.w;
        let y=(1.-(f32(id.y)+random(&seed))/f32(h)*2.)*p.eye.w;
        var d=normalize(forward+right*x+up*y);
        var o=p.eye.xyz;
        var throughput=vec3<f32>(1.);
        var radiance=vec3<f32>(0.);
        for (var bounce=0u; bounce<3u; bounce++) {
            let hit=intersect(o,d);
            if hit.t>1e19 {
                radiance+=throughput*mix(vec3<f32>(0.35,0.42,0.55),vec3<f32>(0.8,0.9,1.2),max(d.y,0.));
                break;
            }
            let entering=dot(d,hit.n)<0.;
            let n=select(-hit.n,hit.n,entering);
            if sample==0u && bounce==0u { base=hit.color.xyz; norm=n; }
            let pos=o+d*hit.t;
            if hit.color.w<0.5 {
                let sun=normalize(p.sun.xyz);
                let cosine=max(dot(n,sun),0.);
                if cosine>0. && intersect(pos+n*0.002,sun).t>1e19 {
                    radiance+=throughput*hit.color.xyz*vec3<f32>(3.5,3.2,2.8)*cosine;
                }
                d=diffuse_dir(n,&seed);
                o=pos+n*0.002;
            } else if hit.color.w<1.5 {
                d=reflect(d,n); o=pos+n*0.002;
            } else {
                let eta=select(1.5,1./1.5,entering);
                let transmitted=refract(d,n,eta);
                let r0=0.04;
                let fresnel=r0+(1.-r0)*pow(1.-clamp(dot(-d,n),0.,1.),5.);
                if dot(transmitted,transmitted)<0.01 || random(&seed)<fresnel {
                    d=reflect(d,n); o=pos+n*0.002;
                } else { d=normalize(transmitted); o=pos-n*0.002; }
            }
            throughput*=hit.color.xyz;
        }
        sum+=radiance;
    }
    beauty[idx]=vec4<f32>(sum/f32(u32(p.settings.z)),1.);
    albedo[idx]=vec4<f32>(base,1.);
    normals[idx]=vec4<f32>(norm,1.);
}
