use super::*;
use nf_eq::GlobalEq;
use std::sync::MutexGuard;

fn locked(control: &Mutex<CorrectionControl>) -> MutexGuard<'_, CorrectionControl> {
    control.lock().expect("correction")
}

fn target(route_id: &str, uid: &str) -> GroupTarget {
    GroupTarget {
        route_id: route_id.to_string(),
        device_uid: uid.to_string(),
        left_channel: 1,
        right_channel: 2,
        sample_rate: 48_000.0,
        trim_db: 0.0,
        muted: false,
        route: nf_live::Route::default(),
    }
}

/// The level of the last block, after enough of them for every fade to end.
fn settled(processor: &mut dyn StereoProcessor) -> f32 {
    let input = [0.25_f32; 1024];
    let mut output = [0.0_f32; 1024];
    for _ in 0..100 {
        processor.process(&input, &mut output, 512);
    }
    output[1023].abs()
}

fn preamp(db: f32) -> GlobalEq {
    GlobalEq {
        preamp_db: db,
        ..GlobalEq::default()
    }
}

#[test]
fn a_change_of_one_output_reaches_its_destination_only() {
    let control = Arc::new(Mutex::new(CorrectionControl::default()));
    locked(&control).play_on("speakers");
    locked(&control).switch(true).expect("on");
    locked(&control).set_eq_of("headphones", preamp(-6.0206));
    let targets = vec![
        target("main", "speakers"),
        target("near", "headphones"),
        target("far", "monitors"),
    ];
    let mut group = GroupSounds::new(targets, Arc::clone(&control));

    let mut chains = group.chains(48_000);
    let plays: Vec<&str> = chains.iter().map(|(t, _)| t.device_uid.as_str()).collect();
    assert_eq!(
        plays,
        ["headphones", "monitors"],
        "the first one is the engine's"
    );
    for (_, chain) in &mut chains {
        chain.as_mut().expect("chain").prepare(48_000.0, 512);
    }
    let [(_, Ok(near)), (_, Ok(far))] = chains.as_mut_slice() else {
        panic!("two chains");
    };
    assert!((settled(near) - 0.125).abs() < 1e-3);
    assert!((settled(far) - 0.25).abs() < 1e-3);

    // The speakers change: nothing is published for the others.
    let before = group.chains[0].plays.clone();
    locked(&control).set_eq_of("speakers", preamp(-12.0));
    group.publish();
    assert_eq!(group.chains[0].plays, before);
    assert!((settled(near) - 0.125).abs() < 1e-3);

    locked(&control).set_eq_of("headphones", preamp(0.0));
    group.publish();
    assert!((settled(near) - 0.25).abs() < 1e-3);
    assert!((settled(far) - 0.25).abs() < 1e-3);
}

#[test]
fn the_software_volume_of_a_group_lowers_every_chain() {
    let control = Arc::new(Mutex::new(CorrectionControl::default()));
    let stage = {
        let control = locked(&control);
        control.set_hardware_controls(false, false);
        control.software_volume_stage()
    };
    let mut group = GroupSounds::new(
        vec![target("main", "speakers"), target("near", "headphones")],
        Arc::clone(&control),
    );
    let chain = group.chains(48_000).remove(0).1.expect("chain");
    let mut leveled = Leveled::new(chain, stage);
    leveled.prepare(48_000.0, 512);
    assert!((settled(&mut leveled) - 0.25).abs() < 1e-3);
    locked(&control).set_software_volume(0.5).expect("volume");
    assert!((settled(&mut leveled) - 0.0625).abs() < 1e-3);
    assert!((leveled.volume() - 0.25).abs() < 1e-3);
    locked(&control).set_software_muted(true);
    assert!(settled(&mut leveled) < 1e-4);
    assert_eq!(leveled.volume(), 0.0);
}
