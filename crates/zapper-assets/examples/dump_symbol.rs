use zapper_assets::swf_import::{import_clip, PathSeg};
fn main() {
    let path = std::env::args().nth(1).unwrap();
    let sym = std::env::args().nth(2).unwrap();
    let frame: usize = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    let data = std::fs::read(&path).unwrap();
    let clip = import_clip(&path, &data).unwrap();
    let e = clip.export(&sym).unwrap();
    println!("{} frame={} ops={}", sym, frame, e.frames[frame].ops.len());
    for (i, op) in e.frames[frame].ops.iter().enumerate() {
        let mut lo=(f32::INFINITY,f32::INFINITY); let mut hi=(f32::NEG_INFINITY,f32::NEG_INFINITY);
        for s in op.path.iter() { if let PathSeg::Move(x,y)|PathSeg::Line(x,y)=s {lo.0=lo.0.min(*x);lo.1=lo.1.min(*y);hi.0=hi.0.max(*x);hi.1=hi.1.max(*y);} }
        println!("{i}: role={:?} alpha={:.2} fill={:?} stroke={:?} m=({:.3},{:.3},{:.3},{:.3},{:.2},{:.2}) local=({:.1},{:.1})..({:.1},{:.1})", op.role, op.alpha, op.fill.as_ref().map(|f| match f { zapper_assets::swf_import::Fill::Solid(c)=>format!("{:02x}{:02x}{:02x}{:02x}",c[0],c[1],c[2],c[3]), _=>"other".into()}), op.stroke.as_ref().map(|s| s.width), op.matrix.a,op.matrix.b,op.matrix.c,op.matrix.d,op.matrix.tx,op.matrix.ty, lo.0,lo.1,hi.0,hi.1);
    }
}
