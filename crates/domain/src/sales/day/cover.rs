//! Leave and leavers (design §9.3): handing a rep's book to one or several colleagues.

/// Which recipient (index into `0..recipients`) gets each unit of `sizes` (a company's people,
/// or 1 for a person with no company), so the people end up as even as whole companies allow:
/// the biggest units first, each to whoever has the fewest so far (the earlier one on a tie).
pub fn split_evenly(sizes: &[u32], recipients: usize) -> Vec<usize> {
    let mut out = vec![0; sizes.len()];
    if recipients == 0 {
        return out;
    }
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|a, b| sizes[*b].cmp(&sizes[*a]));
    let mut load = vec![0u64; recipients];
    for i in order {
        let mut pick = 0;
        for r in 1..recipients {
            if load[r] < load[pick] {
                pick = r;
            }
        }
        load[pick] += u64::from(sizes[i]);
        out[i] = pick;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loads(sizes: &[u32], n: usize) -> Vec<u32> {
        let to = split_evenly(sizes, n);
        let mut l = vec![0; n];
        for (i, r) in to.iter().enumerate() {
            l[*r] += sizes[i];
        }
        l
    }

    #[test]
    fn biggest_first_to_the_least_loaded() {
        assert_eq!(split_evenly(&[1, 3, 2, 2, 1], 2), [0, 0, 1, 1, 0]);
        assert_eq!(loads(&[1, 3, 2, 2, 1], 2), [5, 4]);
        assert_eq!(loads(&[4, 4, 4, 1, 1, 1], 3), [5, 5, 5]);
    }

    #[test]
    fn one_recipient_takes_everything() {
        assert_eq!(split_evenly(&[3, 1, 0], 1), [0, 0, 0]);
        assert!(split_evenly(&[], 2).is_empty());
    }
}
