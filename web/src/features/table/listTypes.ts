import type { Column, Row, RowData, Table } from "@tanstack/react-table";
import type { Features } from "./features";

export type ListTable<T extends RowData> = Table<Features, T>;
export type ListColumn<T extends RowData> = Column<Features, T, unknown>;
export type ListRow<T extends RowData> = Row<Features, T>;
