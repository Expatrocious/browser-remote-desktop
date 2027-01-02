//! How far do programs scroll for so many units? axis X Y finger|continuous|wheel UNITS COUNT [GAP in ms], in the lab only.
use std::time::Duration;
use wayland_client::{Connection, Dispatch, QueueHandle, globals::{GlobalListContents, registry_queue_init}, protocol::{wl_pointer::{Axis, AxisSource}, wl_registry, wl_seat::WlSeat}};
use wayland_protocols_wlr::virtual_pointer::v1::client::{zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1, zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1};

struct Nothing;
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Nothing { fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {} }
wayland_client::delegate_noop!(Nothing: ignore WlSeat);
wayland_client::delegate_noop!(Nothing: ignore ZwlrVirtualPointerManagerV1);
wayland_client::delegate_noop!(Nothing: ignore ZwlrVirtualPointerV1);

fn main() -> anyhow::Result<()> {
    anyhow::ensure!(std::env::var("DESKTOP_LAB").is_ok(), "only in the lab");
    let a: Vec<String> = std::env::args().skip(1).collect();
    let conn = Connection::connect_to_env()?;
    let (g, mut queue) = registry_queue_init::<Nothing>(&conn)?;
    let qh = queue.handle();
    let seat: WlSeat = g.bind(&qh, 1..=7, ())?;
    let all: ZwlrVirtualPointerManagerV1 = g.bind(&qh, 1..=2, ())?;
    let p = all.create_virtual_pointer(Some(&seat), &qh, ());
    let (x, y): (f64, f64) = (a[0].parse()?, a[1].parse()?);
    let now = || { let mut t = libc::timespec { tv_sec: 0, tv_nsec: 0 }; unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut t) }; (t.tv_sec * 1000 + t.tv_nsec / 1_000_000) as u32 };
    p.motion_absolute(now(), (x / 2400.0 * 65536.0).ceil() as u32, (y / 1350.0 * 65536.0).ceil() as u32, 65536, 65536);
    p.frame();
    queue.roundtrip(&mut Nothing)?;
    std::thread::sleep(Duration::from_millis(200));
    let source = match &*a[2] { "finger" => AxisSource::Finger, "continuous" => AxisSource::Continuous, _ => AxisSource::Wheel };
    let (units, count, gap): (f64, u32, u64) = (a[3].parse()?, a[4].parse()?, a.get(5).map_or(Ok(16), |g| g.parse())?);
    for _ in 0..count {
        if source == AxisSource::Wheel { p.axis_discrete(now(), Axis::VerticalScroll, units, (units / 15.0) as i32) } else { p.axis(now(), Axis::VerticalScroll, units) }
        p.axis_source(source);
        p.frame();
        queue.roundtrip(&mut Nothing)?;
        std::thread::sleep(Duration::from_millis(gap));
    }
    p.destroy();
    queue.roundtrip(&mut Nothing)?;
    Ok(())
}
