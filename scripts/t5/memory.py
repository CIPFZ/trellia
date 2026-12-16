import evidence as e


def measure(out):
    return dict(tests=e.regress(out, 'p2_tests::', ['hidden_replacement_drops_only_old_binding_after_last_texture_reference',
                                                   'last_owner_drops_even_invisible_textures_on_next_pass']))


if __name__ == '__main__':
    raise SystemExit(e.probe('memory', measure))
