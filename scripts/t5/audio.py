import evidence as e


def measure(out):
    return dict(tests=e.regress(out, 'audio::', ['restore_plays_only_the_latest_loop_from_the_start',
                                                'startup_failure_backs_off_six_times_then_stops_waking']))


if __name__ == '__main__':
    raise SystemExit(e.probe('audio', measure))
