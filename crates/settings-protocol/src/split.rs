use std::ops::RangeInclusive;

pub fn split(count: u32, among: usize) -> Vec<RangeInclusive<u32>> {
    let among = u32::try_from(among).unwrap_or(u32::MAX);
    let (each, extra) = match among {
        0 => (0, 0),
        among => (count / among, count % among),
    };
    let start = |at: u32| at * each + at.min(extra);
    (0..among).map(|at| start(at) + 1..=start(at + 1)).collect()
}

#[cfg(test)]
mod tests {
    use super::split;

    #[test]
    fn the_first_ones_get_the_rest() {
        let shown = |count, among| {
            let parts = split(count, among).into_iter();
            parts.map(Iterator::collect).collect::<Vec<Vec<u32>>>()
        };
        assert_eq!(shown(9, 3), [[1, 2, 3], [4, 5, 6], [7, 8, 9]]);
        let ten = [vec![1, 2, 3, 4], vec![5, 6, 7], vec![8, 9, 10]];
        assert_eq!(shown(10, 3), ten);
        assert_eq!(shown(2, 3), [vec![1], vec![2], vec![]]);
        assert_eq!(shown(5, 1), [[1, 2, 3, 4, 5]]);
        assert!(shown(5, 0).is_empty());
    }
}
