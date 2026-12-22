//! Solves small systems of linear equations.

/// `None` if the equations have no single solution.
pub fn solve(mut matrix: Vec<Vec<f64>>, mut values: Vec<f64>) -> Option<Vec<f64>> {
    let count = values.len();
    for column in 0..count {
        let pivot = (column..count).max_by(|&a, &b| matrix[a][column].abs().total_cmp(&matrix[b][column].abs()))?;
        if matrix[pivot][column].abs() < 1e-12 {
            return None;
        }
        matrix.swap(column, pivot);
        values.swap(column, pivot);
        let (above, below) = matrix.split_at_mut(column + 1);
        let pivot = &above[column];
        for (offset, row) in below.iter_mut().enumerate() {
            let factor = row[column] / pivot[column];
            row.iter_mut().zip(pivot).skip(column).for_each(|(cell, pivot)| *cell -= factor * pivot);
            values[column + 1 + offset] -= factor * values[column];
        }
    }
    for row in (0..count).rev() {
        let known: f64 = (row + 1..count).map(|index| matrix[row][index] * values[index]).sum();
        values[row] = (values[row] - known) / matrix[row][row];
    }
    Some(values)
}

#[cfg(test)]
mod tests {
    use super::solve;

    #[test]
    fn solves_equations_that_need_reordering() {
        let found = solve(vec![vec![0.0, 2.0], vec![4.0, 2.0]], vec![6.0, 10.0]).unwrap();
        assert!((found[0] - 1.0).abs() < 1e-12 && (found[1] - 3.0).abs() < 1e-12, "{found:?}");
        assert_eq!(solve(vec![vec![1.0, 2.0], vec![2.0, 4.0]], vec![1.0, 2.0]), None);
    }
}
