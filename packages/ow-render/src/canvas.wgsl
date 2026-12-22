// SPDX-License-Identifier: 0BSD
struct Globals {
    view: vec4i,    // logical size, world centre
    screen: vec4i,  // physical size, game height, zoom in 1/256
    ui: vec4i,      // command count, native overlay offset and height
    land: vec4i,    // tile pitch, origin offset, width, visible bottom
    hud: vec4i,     // first HUD command, logical dimensions, light lookup offset
}
struct Command { bounds: vec4i, style: vec4i, data: vec4i }
@group(0) @binding(0) var<uniform> g: Globals;
@group(0) @binding(1) var<storage, read> commands: array<Command>;
@group(0) @binding(2) var<storage, read> bits: array<u32>;
@group(0) @binding(3) var<storage, read> images: array<u32>;

@group(0) @binding(4) var previous: texture_2d<f32>;

@group(0) @binding(5) var<storage, read> atlas: array<u32>;

struct Vertex {
    @builtin(position) position: vec4f,
    @location(0) @interpolate(flat) id: i32,
}
@vertex fn vertex(@builtin(vertex_index) n:u32, @builtin(instance_index) index:u32) -> Vertex {
    let corners = array<vec2i,6>(vec2i(0,0),vec2i(1,0),vec2i(0,1),vec2i(0,1),vec2i(1,0),vec2i(1,1));
    let corner = corners[n];
    var p:vec2f;
    if i32(index) == g.ui.x {
        p = vec2f(vec2i(corner.x*g.screen.x,g.screen.y-g.ui.z+corner.y*g.ui.z));
    } else {
        let r = commands[index].bounds;
        var pos = r.xy+corner*r.zw;
        if i32(index)>=g.hud.x {
            // Invert the nearest-neighbour HUD composite at rectangle edges.
            pos=(clamp(pos,vec2i(0),g.hud.yz)*g.view.xy+g.hud.yz-1)/g.hud.yz;
        }
        pos=clamp(pos,vec2i(0),g.view.xy);
        p = vec2f(pos)*vec2f(g.screen.xz)/vec2f(g.view.xy);
    }
    let clip = p/vec2f(g.screen.xy)*vec2f(2,-2)+vec2f(-1,1);
    return Vertex(vec4f(clip,0,1),i32(index));
}

fn rgb(c:u32) -> vec3f {
    return vec3f(vec3u(c>>16u,c>>8u,c)&vec3u(255u))/255.0;
}
fn world(p:vec2i) -> vec2i {
    // Match Viewport::world's Euclidean division to the left/above centre.
    let d = (p-g.view.xy/2)*256;
    let zoom = g.screen.w;
    return g.view.zw+(d-select(vec2i(0),vec2i(zoom-1),d<vec2i(0)))/zoom;
}
fn solid(p:vec2i,size:vec2i,start:i32,stride:i32) -> bool {
    if any(p<vec2i(0)) || any(p>=size) {return false;}
    let bit = u32((start+p.y*stride)*8+p.x);
    return (bits[bit>>5u] & (1u<<(bit&31u))) != 0u;
}

// The collision layer and the indexed picture use the same 64x64 tiles.
// Object masks keep their original linear layout.
fn terrain_pixel(pos:vec2i) -> i32 {
    let tile=(pos.y/64)*g.land.x+pos.x/64-g.land.y;
    return tile*4096+(pos.y&63)*64+(pos.x&63);
}
fn terrain_solid(pos:vec2i,size:vec2i) -> bool {
    if any(pos<vec2i(0)) || any(pos>=size) {return false;}
    let bit=u32(terrain_pixel(pos));
    return (bits[bit>>5u] & (1u<<(bit&31u)))!=0u;
}
fn terrain_byte(offset:i32) -> u32 {
    return (bits[offset>>2u]>>((u32(offset)&3u)*8u))&255u;
}
fn byte_at(offset:i32) -> u32 {
    return (atlas[offset>>2u]>>((u32(offset)&3u)*8u))&255u;
}

// Graphic::draw packs mirror and transpose into the low three bits.
// The next bits select poison, additive and lookup blending, then dither parity.
fn blend_sprite(color:u32, flags:i32, screen:vec2i) -> vec4f {
    var src=vec3i(round(rgb(color)*255.0));
    if (flags&8)!=0 {src=min(src+vec3i(28,67,35),vec3i(255));}
    if (flags&48)!=0 {
        let dst=vec3i(round(textureLoad(previous,screen,0).rgb*255.0));
        if (flags&16)!=0 {
            src=min(src+dst,vec3i(255));
        } else {
            let at=g.hud.w+src*256+dst;
            src=vec3i(vec3u(byte_at(at.x),byte_at(at.y),byte_at(at.z)));
        }
    }
    return vec4f(vec3f(src)/255.0,1);
}

@fragment fn pixel(v:Vertex) -> @location(0) vec4f {
    let screen = vec2i(v.position.xy);
    if v.id == g.ui.x {
        let y=screen.y-g.screen.y+g.ui.z;
        let c=images[g.ui.y+y*g.screen.x+screen.x];
        if (c & 0xffffffu)==0xff00ffu {discard;}
        return vec4f(rgb(c),1);
    }
    let cmd=commands[v.id];
    let d=cmd.data;
    var p=screen*g.view.xy/g.screen.xz;
    if v.id>=g.hud.x {p=p*g.hud.yz/g.view.xy;}
    let q=p-cmd.bounds.xy;
    var c=u32(cmd.style.y);
    var alpha=1.0;
    switch cmd.style.x {
        case 1: {
            let at = cmd.style.y;
            let pos = world(p);
            let water=g.view.y/2+(((d.w-g.view.w)*g.screen.w)>>8u);
            c=atlas[at];
            if cmd.style.z!=0 {
                let sky=atlas[at+1];
                let bands=cmd.style.w!=0;
                let level=select(p.y, ((p.y+1)*8-1)/max(1,g.view.y),bands);
                let ink=(vec3u(sky>>16u,sky>>8u,sky)&vec3u(255u))*u32(level)/u32(select(max(1,g.view.y-1),7,bands));
                c=(ink.x<<16u)|(ink.y<<8u)|ink.z;
            }
            if p.y>=water {c=atlas[at+select(3,2,p.y==water)];}
            if terrain_solid(pos,d.xy) {c=atlas[at+select(4,5,pos.y>=d.w)];}
        }
        case 2,7: { // Collision shape and placement preview
            let pos=world(p)-d.xy;
            let size=d.zw-d.xy;
            let start=cmd.style.z;
            let stride=cmd.style.w;
            if !solid(pos,size,start,stride) {discard;}
            if cmd.style.x==7 {
                let x=vec2i(1,0);
                let y=vec2i(0,1);
                let inside=solid(pos+x,size,start,stride) && solid(pos-x,size,start,stride)
                        && solid(pos+y,size,start,stride) && solid(pos-y,size,start,stride);
                alpha=select(222.0,69.0,inside)/256.0;
            }
        }
        case 3: { // Seven 5-bit glyph rows, packed into two words
            let cell=q/d.z;
            let row=u32(d[cell.y/4])>>(8u*(u32(cell.y)&3u));
            if (row & (16u>>u32(cell.x)))==0u {discard;}
        }
        case 4: { // Integer line with the same tie break as the software path
            let delta=abs(d.zw-d.xy);
            let dist=abs(p-d.xy);
            let steep=delta.y>delta.x;
            let a=select(delta,delta.yx,steep);
            let b=select(dist,dist.yx,steep);
            if b.y!=(b.x*a.y+a.x/2)/max(a.x,1) {discard;}
        }
        case 5: {
            let r=abs(p-d.xy);
            let minor=min(r.x,r.y);
            let major=max(r.x,r.y);
            if major!=i32(round(sqrt(f32(d.z*d.z-minor*minor)))) {discard;}
            alpha=f32(d.w)/256.0;
            if minor==0 || minor==major {alpha=alpha*(2.0-alpha);}
        }
        case 6: { c=images[p.y*g.view.x+p.x]; }
        case 8: { // Terrain palette followed by two border colours
            let pos=world(p);
            let pal=cmd.style.y;
            if any(pos<vec2i(0)) || pos.x>=g.land.z || pos.y>=g.land.w {discard;}
            if any(pos<d.xy) || any(pos>=d.zw) {
                c=atlas[pal+256+(((pos.x-pos.y+4)>>3u)&1)];
            } else {
                let index=terrain_byte(terrain_pixel(pos));
                if index==0u {discard;}
                c=atlas[pal+i32(index)];
            }
        }
        case 9,10,11: { // Stretched sky, repeating scenery/water, individual particles
            var pos=world(p)-d.xy;
            if cmd.style.x!=11 {
                // Explicit floor division also wraps negative world coordinates on Vulkan.
                let tile=(pos.x-select(0,d.z-1,pos.x<0))/d.z;
                pos.x-=tile*d.z;
            }
            if cmd.style.x==9 {
                let height=i32(atlas[cmd.style.z+256]);
                pos.y=clamp(pos.y,0,height-1)*d.w/height;
            }
            if any(pos<vec2i(0)) || any(pos>=d.zw) {discard;}
            let index=byte_at(cmd.style.y+pos.y*cmd.style.w+pos.x);
            if index==0u && cmd.style.x!=9 {discard;}
            c=atlas[cmd.style.z+i32(index)];
        }
        case 12: {
            let at=u32(p.y);
            let scale=max(1u,u32(g.view.y-1));
            let ink=(vec3u(c>>16u,c>>8u,c)&vec3u(255u))*at/scale;
            c=(ink.x<<16u)|(ink.y<<8u)|ink.z;
        }
        case 13: {
            let pos=world(p);
            if !terrain_solid(pos,d.xy) {discard;}
            c=select(u32(cmd.style.y),u32(cmd.style.z),pos.y>=d.w);
        }
        case 14: { // Mirror each axis before transposing into the stored frame.
            let flags=d.w;
            if (flags&192)!=0 && (flags&(64<<u32((p.x^p.y)&1)))==0 {discard;}
            // Palette header holds oriented width, height and colour count.
            let pal=cmd.style.z;
            let size=vec2i(i32(atlas[pal]),i32(atlas[pal+1]));
            var pos=(q*256+d.xy)/d.z;
            pos=select(pos,size-1-pos,(vec2i(flags)&vec2i(1,2))!=vec2i(0));
            if (flags&4)!=0 {pos=pos.yx;}
            let index=byte_at(cmd.style.y+pos.y*cmd.style.w+pos.x);
            if index==0u || index>=atlas[pal+2] {discard;}
            return blend_sprite(atlas[pal+3+i32(index)],flags,screen);
        }
        case 15: { // HUD glyphs, icons and team flags
            let pos=q+d.xy;
            let row=cmd.style.y+pos.y*cmd.style.w;
            var index=byte_at(row+pos.x);
            if d.z!=0 {index=(byte_at(row+pos.x/8)>>u32(pos.x&7))&1u;}
            if index==0u && d.w==0 {discard;}
            c=atlas[cmd.style.z+i32(index)];
            if c==0xffffffffu {discard;}
        }
        case 16: {if ((p.x-d.x+p.y)&1)!=0 {discard;}}
        case 18: {alpha=f32(cmd.style.z)/256.0;}
        case 17: { // A chip copies one already drawn landscape pixel.
            if (q.x==0 || q.x==3) && (q.y==0 || q.y==3) {discard;}
            let at=(d.xy*g.screen.xz+g.view.xy-1)/g.view.xy;
            return textureLoad(previous,at,0);
        }
        default: {} // Solid rectangle
    }
    return vec4f(rgb(c),alpha);
}
