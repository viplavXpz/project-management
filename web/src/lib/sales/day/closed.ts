/** The built-in closed statuses a parked lead can be closed as (design §6.2). */
export const CLOSED_STATUSES: { value: string; label: string }[] = [
	{ value: 'NI', label: 'Not interested' },
	{ value: 'NNF', label: 'No number found' },
	{ value: 'LO', label: 'Left org' },
	{ value: 'UNFIT', label: 'Unfit' },
	{ value: 'IRRELEVANT', label: 'Irrelevant' },
	{ value: 'RE', label: 'Repetitive entry' },
	{ value: 'COLD', label: 'Cold' },
	{ value: 'DC_IRRELEVANT', label: 'DC irrelevant' },
	{ value: 'NS', label: 'NS' },
	{ value: 'IN', label: 'International number' },
	{ value: 'CO', label: 'Company onboarded' }
];
