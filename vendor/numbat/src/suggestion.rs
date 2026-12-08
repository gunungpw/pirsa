/// Optimal string alignment (restricted Damerau-Levenshtein) distance.
fn damerau_levenshtein(left: &str, right: &str) -> usize {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let mut distances = vec![vec![0usize; right.len() + 1]; left.len() + 1];

    for (index, row) in distances.iter_mut().enumerate() {
        row[0] = index;
    }
    for index in 0..=right.len() {
        distances[0][index] = index;
    }

    for i in 1..=left.len() {
        for j in 1..=right.len() {
            let substitution = usize::from(left[i - 1] != right[j - 1]);
            let mut distance = (distances[i - 1][j] + 1)
                .min(distances[i][j - 1] + 1)
                .min(distances[i - 1][j - 1] + substitution);

            if i > 1 && j > 1 && left[i - 1] == right[j - 2] && left[i - 2] == right[j - 1] {
                distance = distance.min(distances[i - 2][j - 2] + 1);
            }

            distances[i][j] = distance;
        }
    }

    distances[left.len()][right.len()]
}

pub fn did_you_mean<S: AsRef<str>, T: AsRef<str>>(
    entries: impl Iterator<Item = S>,
    user_input: T,
) -> Option<String> {
    if user_input.as_ref().len() < 3 {
        return None;
    }

    let input_lower = user_input.as_ref().to_lowercase();

    entries
        .map(|ref id| {
            let id_lower = id.as_ref().to_lowercase();
            let edit_dist = damerau_levenshtein(&id_lower, &input_lower);

            // Also consider substring matches: if the input is a substring
            // of the entry (e.g. "Density" matching "MassDensity"), use half
            // the length difference as the effective distance, since a
            // substring match is a stronger signal than random edits.
            let substr_dist = if input_lower.len() >= 3 && id_lower.contains(&input_lower) {
                (id_lower.len() - input_lower.len()) / 2
            } else {
                usize::MAX
            };

            (id.as_ref().to_string(), edit_dist.min(substr_dist))
        })
        .min_by(|(id_a, dist_a), (id_b, dist_b)| dist_a.cmp(dist_b).then(id_a.cmp(id_b)))
        .filter(|(id, dist)| id.len() >= 2 && *dist <= 3)
        .map(|(id, _)| id)
}
