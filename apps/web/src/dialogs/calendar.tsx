import dayjs, { type Dayjs } from "dayjs";
import { DateCalendar } from "@mui/x-date-pickers/DateCalendar";

/** YYYY-MM-DD to the calendar's value (a local civil date; the app's tz only matters when a time is attached). */
export const toDayjs = (ymd: string | null): Dayjs | null => (ymd ? dayjs(ymd) : null);
export const fromDayjs = (d: Dayjs): string => d.format("YYYY-MM-DD");

/** A stable slot component (an inline arrow would remount the slot on every render). */
const NoSwitchViewButton = () => null;

type Props = { value: string | null; onChange(ymd: string): void; defaultYmd: string };

/** A month grid: S M T W T F S, today ringed, the selection filled. */
export function Calendar({ value, onChange, defaultYmd }: Props) {
  return (
    <DateCalendar
      value={toDayjs(value)}
      referenceDate={dayjs(defaultYmd)}
      onChange={(d) => d && onChange(fromDayjs(d))}
      showDaysOutsideCurrentMonth
      views={["day"]}
      slots={{ switchViewButton: NoSwitchViewButton }}
      sx={{ width: 300, height: "auto", maxHeight: 340, "& .MuiDayCalendar-weekContainer .MuiPickersDay-dayOutsideMonth": { color: "text.disabled" } }}
    />
  );
}
