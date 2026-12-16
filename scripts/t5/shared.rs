fn shared_matrix() {
    // Inserted at the start of the G3 memory probe. Reserve value storage before
    // entering the heap interval. The two pose buffers alternate.
    for (clips, count) in [(1, 1), (1, 10), (1, 100), (10, 100), (50, 100)] {
        let mut players = Vec::with_capacity(count);
        mark(130001);
        let c = Character::build(model(clips, true)).unwrap();
        mark(130003);
        for k in 0..count {
            players.push(Performer::new(c.clone(), k as u32).unwrap());
        }
        assert_eq!(Arc::strong_count(&c), count + 1);
        mark(130005);
        for marker in [130007, 130009, 130011] {
            for p in &mut players {
                let frame = p.advance_with_pose(DT, &[], place(1)).unwrap();
                assert_eq!(frame.pose.parts().len(), 20);
                black_box(frame);
            }
            mark(marker);
        }
        drop(players);
        assert_eq!(Arc::strong_count(&c), 1);
    }
}
