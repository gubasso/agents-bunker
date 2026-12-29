//! The filter that closes the key store of the kernel to a command.

/// Each form of a program, as `AUDIT_ARCH_*` of the kernel names it, with its
/// number of `add_key`. The numbers of `request_key` and `keyctl` follow.
const FORMS: [(u32, u32); 4] = [
    (0xC000_003E, 248), // x86_64, and x32
    (0x4000_0003, 286), // x86 with 32 bits
    (0xC000_00B7, 217), // aarch64
    (0x4000_0028, 309), // ARM with 32 bits
];

/// The bit that marks a call of the x32 form.
const X32: u32 = 0x4000_0000;

const ALLOW: u32 = 0x7FFF_0000;
/// Refuses a call with `ENOSYS`, so a program goes on as on a kernel with no
/// key store.
const REFUSE: u32 = 0x0005_0000 | 0x26;

/// The filter as `bwrap --seccomp` reads it: a list of `struct sock_filter`. A
/// program in a form that it does not know gets no call at all.
/// SATISFIES jail:host-sockets-are-closed
pub fn filter() -> Vec<u8> {
    let mut steps = vec![(0x20, 0, 0, 4)]; // load the form
    for (form, first) in FORMS {
        steps.extend([
            (0x15, 0, 6, form),  // another form: go to the next group
            (0x20, 0, 0, 0),     // load the number of the call
            (0x54, 0, 0, !X32),  // take the bit out
            (0x14, 0, 0, first), // subtract
            (0x35, 0, 1, 3),     // 0, 1, and 2 are the three calls
            (0x06, 0, 0, ALLOW),
            (0x06, 0, 0, REFUSE),
        ]);
    }
    steps.push((0x06, 0, 0, REFUSE));
    let bytes = |(code, yes, no, value): (u16, u8, u8, u32)| {
        [&code.to_ne_bytes()[..], &[yes, no], &value.to_ne_bytes()].concat()
    };
    steps.into_iter().flat_map(bytes).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer that fails a call with error 38, `Function not implemented`.
    const ENOSYS: u32 = 0x0005_0026;

    /// What the kernel does with a call, by the steps of the filter.
    fn answer(form: u32, call: u32) -> u32 {
        let filter = filter();
        let (steps, rest) = filter.as_chunks::<8>();
        assert_eq!(rest.len(), 0);
        let (mut value, mut at) = (0_u32, 0);
        loop {
            let step = steps[at];
            let number = u32::from_ne_bytes(*step.last_chunk().expect("a number"));
            at += 1;
            let mut jump = |is_so| at += usize::from(step[if is_so { 2 } else { 3 }]);
            match u16::from_ne_bytes([step[0], step[1]]) {
                0x20 => value = if number == 4 { form } else { call },
                0x15 => jump(value == number),
                0x35 => jump(value >= number),
                0x54 => value &= number,
                0x14 => value = value.wrapping_sub(number),
                0x06 => return number,
                code => panic!("{code:#x} is no step"),
            }
        }
    }

    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn each_form_refuses_the_three_calls_only() {
        for (form, first) in [
            (0xC000_003E, 248),
            (0xC000_003E, 0x4000_0000 + 248),
            (0x4000_0003, 286),
            (0xC000_00B7, 217),
            (0x4000_0028, 309),
        ] {
            for call in first..first + 3 {
                assert_eq!(answer(form, call), ENOSYS, "{form:#x} {call}");
            }
            for call in [0, 1, first - 1, first + 3, 435, u32::MAX] {
                assert_eq!(answer(form, call), 0x7FFF_0000, "{form:#x} {call}");
            }
        }
    }

    /// VERIFIES jail:host-sockets-are-closed
    #[test]
    fn an_unknown_form_gets_no_call() {
        // RISC-V, and x86_64 in the other byte order.
        for form in [0xC000_00F3, 0x8000_003E, 0] {
            for call in [0, 1, 60, 217, 248, 286, 309] {
                assert_eq!(answer(form, call), ENOSYS, "{form:#x} {call}");
            }
        }
    }
}
